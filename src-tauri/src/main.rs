#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod deleting;
mod duplicates;
mod organizing;
mod photos;
#[cfg(test)]
mod tests;
mod view;

use std::{
    io,
    panic::{self, AssertUnwindSafe},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

use photogrouper_core::{
    board::{Board, Edit, Group},
    model::GeoPoint,
    places::propose_home,
};
use photogrouper_infra::{
    delete::DeletePlan,
    gazetteer::{nearest, suggest_name},
    journal::Journal,
    library::{Progress, load_with},
    organize::organized_folders,
    plan::Plan,
    scan::ScanOptions,
    thumbnails::prune,
    workspace::{Workspace, data_dir},
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

use view::View;

const CACHE_LIMIT: u64 = 2 * 1024 * 1024 * 1024;

/// The folder under review.
struct Open {
    root: PathBuf,
    board: Board,
    workspace: Workspace,
    proposed_home: Option<(GeoPoint, usize)>,
    ignored: usize,
    errors: Vec<(String, String)>,
    /// Distinguishes image URLs from those of a previously opened folder.
    generation: u32,
    save_error: Option<String>,
    include_subfolders: bool,
    /// The plan on screen, cleared by any change so that only what was
    /// previewed can run.
    plan: Option<(u32, Plan)>,
    /// Likewise for a deletion.
    deletion: Option<(u32, DeletePlan)>,
    plans_made: u32,
    /// An organize or undo that did not finish.
    pending: Option<organizing::Operation>,
    /// The nearest town to each photo, by photo ID.
    places: Vec<Option<&'static str>>,
}

impl Open {
    /// What to call a group the user has not named.
    fn suggested_name(&self, group: &Group) -> Option<String> {
        if group.kind.is_tray() {
            return None;
        }
        let photos: Vec<_> = group
            .photos
            .iter()
            .map(|&id| &self.board.photos()[id as usize])
            .collect();
        suggest_name(&photos, &self.places, self.board.homes())
    }

    fn save(&mut self) {
        self.save_error = self
            .workspace
            .save(&self.board.saved())
            .err()
            .map(|e| e.to_string());
    }
}

struct App {
    data: PathBuf,
    open: Mutex<Option<Open>>,
    scan: Mutex<Option<Arc<Progress>>>,
    generation: AtomicU32,
    launch_folder: Mutex<Option<PathBuf>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic in one command must not disable the rest of the app.
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Serialize, Clone)]
struct ScanProgress {
    done: usize,
    total: usize,
}

fn open_folder(app: AppHandle, root: PathBuf, include_subfolders: bool) -> Result<View, String> {
    let state = app.state::<App>();
    with_progress(&app, |progress| {
        read_folder(&state, root, include_subfolders, progress)
    })
}

/// Runs one long task at a time, reporting its progress and allowing it to be
/// cancelled.
fn with_progress<T>(
    app: &AppHandle,
    work: impl FnOnce(&Progress) -> Result<T, String>,
) -> Result<T, String> {
    let state = app.state::<App>();
    let progress = Arc::new(Progress::default());
    {
        let mut scan = lock(&state.scan);
        if scan.is_some() {
            return Err("Another task is still running.".into());
        }
        *scan = Some(progress.clone());
    }

    let reporter = {
        let (app, progress) = (app.clone(), progress.clone());
        let finished = Arc::new(AtomicU32::new(0));
        let flag = finished.clone();
        let handle = thread::spawn(move || {
            while flag.load(Relaxed) == 0 {
                let update = ScanProgress {
                    done: progress.done.load(Relaxed),
                    total: progress.total.load(Relaxed),
                };
                let _ = app.emit("scan-progress", update);
                thread::sleep(Duration::from_millis(100));
            }
        });
        (finished, handle)
    };

    // A panic must not leave the app believing a task is still running.
    let result = panic::catch_unwind(AssertUnwindSafe(|| work(&progress)))
        .unwrap_or_else(|_| Err("Something went wrong.".into()));
    reporter.0.store(1, Relaxed);
    let _ = reporter.1.join();
    *lock(&state.scan) = None;
    result
}

fn read_folder(
    state: &App,
    root: PathBuf,
    include_subfolders: bool,
    progress: &Progress,
) -> Result<View, String> {
    let workspace = Workspace::for_folder(&state.data, &root);
    let journals = Journal::list(&workspace.operations())
        .map_err(|e| format!("The history of this folder could not be read: {e}"))?;
    let options = ScanOptions {
        include_subfolders,
        excluded: organized_folders(&journals, &root),
    };
    let library = load_with(&root, &options, progress).map_err(|e| match e.kind() {
        io::ErrorKind::Interrupted => "Cancelled.".to_string(),
        _ => format!("Could not read the folder: {e}"),
    })?;
    let saved = workspace
        .load()
        .map_err(|e| format!("Your saved work for this folder could not be read: {e}"))?;
    let proposed_home = propose_home(&library.photos);
    let places = library
        .photos
        .iter()
        .map(|p| p.location.and_then(nearest))
        .collect();
    let open = Open {
        places,
        root,
        board: Board::new(library.photos, &saved),
        workspace,
        proposed_home,
        ignored: library.ignored.len(),
        errors: library.errors,
        generation: state.generation.fetch_add(1, Relaxed) + 1,
        save_error: None,
        include_subfolders,
        plan: None,
        deletion: None,
        plans_made: 0,
        pending: journals
            .iter()
            .find(|j| j.interrupted)
            .map(organizing::Operation::from),
    };
    let view = view::build(&open);
    *lock(&state.open) = Some(open);
    Ok(view)
}

/// Runs blocking work away from the UI thread.
async fn background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())
}

/// The picker opens here, so the web view never handles a path.
#[tauri::command]
async fn choose_folder(app: AppHandle, include_subfolders: bool) -> Result<Option<View>, String> {
    background(move || {
        let Some(picked) = app.dialog().file().blocking_pick_folder() else {
            return Ok(None);
        };
        let root = picked.into_path().map_err(|e| e.to_string())?;
        open_folder(app, root, include_subfolders).map(Some)
    })
    .await?
}

/// Opens the folder named on the command line, once.
#[tauri::command]
async fn open_launch_folder(app: AppHandle) -> Result<Option<View>, String> {
    background(move || {
        let folder = lock(&app.state::<App>().launch_folder).take();
        folder.map(|root| open_folder(app, root, true)).transpose()
    })
    .await?
}

/// Reads the open folder again, to pick up changes made outside the app. If it
/// fails or is cancelled, the folder stays open as it was.
#[tauri::command]
async fn rescan(app: AppHandle) -> Result<View, String> {
    background(move || {
        let (root, include_subfolders) = {
            let state = app.state::<App>();
            let guard = lock(&state.open);
            let open = guard.as_ref().ok_or("No folder is open.")?;
            (open.root.clone(), open.include_subfolders)
        };
        open_folder(app, root, include_subfolders)
    })
    .await?
}

/// Hands a video to the player Windows uses for it.
#[tauri::command]
fn open_video(state: State<App>, generation: u32, id: u32) -> Result<(), String> {
    let file = photos::video_file(&state, generation, id).ok_or("That video is not available.")?;
    tauri_plugin_opener::open_path(file, None::<&str>).map_err(|e| e.to_string())
}

#[tauri::command]
fn cancel_scan(state: State<App>) {
    if let Some(progress) = lock(&state.scan).as_ref() {
        progress.cancel.store(true, Relaxed);
    }
}

fn change(
    state: &App,
    change: impl FnOnce(&mut Open) -> Result<(), &'static str>,
) -> Result<View, String> {
    let mut guard = lock(&state.open);
    let open = guard.as_mut().ok_or("No folder is open.")?;
    change(open)?;
    open.plan = None;
    open.deletion = None;
    open.save();
    Ok(view::build(open))
}

#[tauri::command]
async fn apply_edit(app: AppHandle, edit: Edit) -> Result<View, String> {
    background(move || make_edit(&app.state::<App>(), edit)).await?
}

fn make_edit(state: &App, edit: Edit) -> Result<View, String> {
    // Home locations are set through `set_home`, which checks them.
    if matches!(edit, Edit::Homes { .. }) {
        return Err("Unsupported edit.".into());
    }
    change(state, |open| open.board.apply(edit))
}

#[tauri::command]
async fn answer_home(app: AppHandle, accept: bool, at: Option<GeoPoint>) -> Result<View, String> {
    background(move || set_home(&app.state::<App>(), accept, at)).await?
}

/// Records the answer about home. `at` is where the user moved the suggestion
/// to on the map.
fn set_home(state: &App, accept: bool, at: Option<GeoPoint>) -> Result<View, String> {
    let on_earth =
        |p: GeoPoint| (-90.0..=90.0).contains(&p.lat) && (-180.0..=180.0).contains(&p.lon);
    if at.is_some_and(|p| !on_earth(p)) {
        return Err("That is not a place on the map.".into());
    }
    change(state, |open| {
        let proposed = open.proposed_home.map(|(p, _)| p);
        let homes = at.or(proposed).filter(|_| accept);
        open.board.apply(Edit::Homes {
            homes: homes.into_iter().collect(),
        })
    })
}

#[tauri::command]
async fn undo(app: AppHandle, redo: bool) -> Result<View, String> {
    background(move || {
        change(&app.state::<App>(), |open| {
            if redo {
                open.board.redo();
            } else {
                open.board.undo();
            }
            Ok(())
        })
    })
    .await?
}

fn main() {
    let data = data_dir().expect("no app data folder");
    let _ = prune(&data.join("thumbs"), CACHE_LIMIT);
    let launch_folder = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        // The Windows Shell, which makes thumbnails, rejects forward slashes.
        .and_then(|p| std::path::absolute(p).ok());

    tauri::Builder::default()
        // A second copy could move files under the first one's feet, so it
        // only brings the running window forward.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(App {
            data,
            open: Mutex::new(None),
            scan: Mutex::new(None),
            generation: AtomicU32::new(0),
            launch_folder: Mutex::new(launch_folder),
        })
        .register_asynchronous_uri_scheme_protocol("photo", photos::serve)
        .invoke_handler(tauri::generate_handler![
            choose_folder,
            open_launch_folder,
            rescan,
            cancel_scan,
            open_video,
            apply_edit,
            answer_home,
            undo,
            deleting::delete_preview,
            deleting::delete_files,
            duplicates::find_duplicates,
            organizing::build_plan,
            organizing::choose_destination,
            organizing::use_opened_folder,
            organizing::execute_plan,
            organizing::history,
            organizing::undo_operation,
            organizing::resume_operation,
            organizing::dismiss_operation
        ])
        .run(tauri::generate_context!())
        .expect("error while running PhotoGrouper");
}
