//! Preview, move, and undo. The web view refers to plans and operations by ID;
//! it never supplies a path.

use std::{
    env,
    path::{Path, PathBuf},
};

use photogrouper_core::{
    board::{Board, Group, GroupKind},
    companion::is_video,
    naming::{Naming, RangeStyle, date_span, prefix},
};
use photogrouper_infra::{
    fsops::RealFs,
    journal::Journal,
    library::Progress,
    organize::{self, Both, Report},
    plan::{Plan, Selected, build, destination_problem},
    sync::{leaving, sync_folders},
    workspace::Workspace,
};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

use crate::{App, Open, background, lock, open_folder, view::View, with_progress};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    id: String,
    /// Seconds since 1970.
    created: u64,
    total: usize,
    moved: usize,
    interrupted: bool,
}

impl From<&Journal> for Operation {
    fn from(journal: &Journal) -> Self {
        Self {
            id: journal.id.clone(),
            created: journal.created,
            total: journal.moves.len(),
            moved: journal.moved(),
            interrupted: journal.interrupted,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanView {
    id: u32,
    folders: Vec<FolderView>,
    photos: usize,
    /// How many of `photos` are videos.
    videos: usize,
    companions: usize,
    renamed: Vec<(String, String)>,
    blocked: Vec<(String, String)>,
    warnings: Vec<String>,
    /// Why nothing can be moved.
    problem: Option<String>,
    /// Shown, never sent back.
    destination: String,
    custom_destination: bool,
    copies: bool,
    dates: Option<Dates>,
}

/// The date styles written out with the dates of the photos being moved, so the
/// choice shows what the folders will really be called.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Dates {
    short: String,
    full: String,
    start_only: String,
    /// False when every folder covers one day, so the styles look alike.
    several_days: bool,
}

/// Taken from the first folder covering several days, or else the first folder.
fn examples(groups: &[Selected], naming: &Naming) -> Option<Dates> {
    let spans: Vec<_> = groups
        .iter()
        .filter_map(|g| date_span(g.photos.iter().copied(), naming))
        .collect();
    let several = spans.iter().find(|(first, last)| first != last);
    let span = *several.or_else(|| spans.first())?;
    Some(Dates {
        short: prefix(span, RangeStyle::Short),
        full: prefix(span, RangeStyle::Full),
        start_only: prefix(span, RangeStyle::StartOnly),
        several_days: several.is_some(),
    })
}

#[derive(Serialize)]
struct FolderView {
    path: String,
    existing: bool,
    photos: usize,
}

#[derive(Serialize)]
pub struct Outcome {
    done: usize,
    problems: Vec<(String, String)>,
    stopped: Option<String>,
    view: View,
}

#[tauri::command]
pub async fn build_plan(app: AppHandle) -> Result<PlanView, String> {
    background(move || preview_move(&app.state::<App>())).await?
}

pub(crate) fn preview_move(state: &App) -> Result<PlanView, String> {
    let mut guard = lock(&state.open);
    let open = guard.as_mut().ok_or("No folder is open.")?;
    if open.pending.is_some() {
        return Err("Finish or set aside the interrupted operation first.".into());
    }
    let names = ready_names(open);
    let groups = ready_groups(&open.board, &names);
    if groups.is_empty() {
        return Err("Mark at least one group as ready to move.".into());
    }
    let destination = open
        .board
        .destination()
        .map_or_else(|| open.root.clone(), PathBuf::from);
    let mut plan = build(
        &RealFs,
        &open.root,
        &destination,
        &groups,
        &open.board.naming(),
    );
    if let Some(problem) = destination_problem(&RealFs, &destination, &forbidden(state)) {
        plan.problem = Some(problem);
    }
    if let Some(service) = leaving(&sync_folders(), &open.root, &destination) {
        plan.warnings.push(format!(
            "These photos will be removed from {service}, on this and your other devices."
        ));
    }
    // A plan with a problem must not be runnable.
    if plan.problem.is_some() {
        plan.moves.clear();
        plan.folders.clear();
    }
    let dates = examples(&groups, &open.board.naming());
    open.plans_made += 1;
    let photos = plan.folders.iter().map(|f| f.photos).sum();
    // Each set's first file is the photo or video itself.
    let mut sets = std::collections::HashSet::new();
    let videos = plan
        .moves
        .iter()
        .filter(|m| sets.insert(m.set) && is_video(&m.from))
        .count();
    let view = PlanView {
        id: open.plans_made,
        photos,
        videos,
        companions: plan.moves.len().saturating_sub(photos),
        problem: plan.problem.clone(),
        destination: destination.display().to_string(),
        custom_destination: open.board.destination().is_some(),
        copies: plan.copy_bytes.is_some(),
        dates,
        folders: plan
            .folders
            .iter()
            .map(|f| FolderView {
                path: f.path.clone(),
                existing: f.existing,
                photos: f.photos,
            })
            .collect(),
        renamed: plan.renamed.clone(),
        blocked: plan.blocked.clone(),
        warnings: plan.warnings.clone(),
    };
    open.plan = Some((open.plans_made, plan));
    Ok(view)
}

/// Places nothing may be moved into.
fn forbidden(state: &App) -> Vec<PathBuf> {
    [
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ]
    .iter()
    .filter_map(env::var_os)
    .map(PathBuf::from)
    .chain([state.data.clone()])
    .collect()
}

fn set_destination(app: &AppHandle, destination: Option<PathBuf>) -> Result<View, String> {
    crate::change(&app.state::<App>(), |open| {
        // Choosing the opened folder itself is the default.
        let chosen = destination
            .map(|d| d.to_string_lossy().into_owned())
            .filter(|d| d.to_lowercase() != open.root.to_string_lossy().to_lowercase());
        open.board.set_destination(chosen);
        Ok(())
    })
}

/// The picker opens here, so the web view never supplies a path.
#[tauri::command]
pub async fn choose_destination(app: AppHandle) -> Result<Option<View>, String> {
    background(move || {
        let Some(picked) = app.dialog().file().blocking_pick_folder() else {
            return Ok(None);
        };
        let path = picked.into_path().map_err(|e| e.to_string())?;
        if let Some(problem) = destination_problem(&RealFs, &path, &forbidden(&app.state::<App>()))
        {
            return Err(problem);
        }
        set_destination(&app, Some(path)).map(Some)
    })
    .await?
}

#[tauri::command]
pub async fn use_opened_folder(app: AppHandle) -> Result<View, String> {
    background(move || set_destination(&app, None)).await?
}

fn ready(board: &Board) -> impl Iterator<Item = &Group> {
    board
        .groups()
        .iter()
        .filter(|g| g.ready && matches!(g.kind, GroupKind::Suggested | GroupKind::Manual))
}

/// The typed name, or failing that the place.
fn ready_names(open: &Open) -> Vec<Option<String>> {
    ready(&open.board)
        .map(|g| g.name.clone().or_else(|| open.suggested_name(g)))
        .collect()
}

fn ready_groups<'a>(board: &'a Board, names: &'a [Option<String>]) -> Vec<Selected<'a>> {
    ready(board)
        .zip(names)
        .map(|(g, name)| Selected {
            name: name.as_deref(),
            photos: g
                .photos
                .iter()
                .filter(|&&id| !board.is_excluded(id))
                .map(|&id| &board.photos()[id as usize])
                .collect(),
        })
        .collect()
}

/// Takes the open folder away, so nothing can edit it while files move, then
/// reads it again.
fn operate(
    app: AppHandle,
    work: impl FnOnce(&Open, &Progress) -> Result<Report, String>,
) -> Result<Outcome, String> {
    let state = app.state::<App>();
    let (open, result) = with_progress(&app, |progress| {
        let open = lock(&state.open).take().ok_or("No folder is open.")?;
        let result = work(&open, progress);
        Ok((open, result))
    })?;
    let view = open_folder(app.clone(), open.root.clone(), open.include_subfolders);
    conclude(&state, open, result, view)
}

/// What to tell the user after files moved and the folder was read again.
pub(crate) fn conclude(
    state: &App,
    open: Open,
    result: Result<Report, String>,
    view: Result<View, String>,
) -> Result<Outcome, String> {
    // If the folder cannot be read after stopping early, perhaps because its
    // drive has gone, keep it on screen so the operation can be resumed.
    let stopped = result.as_ref().map_or(true, |r| r.stopped.is_some());
    let view = match view {
        Err(_) if stopped => Ok(keep_open(state, open)),
        view => view,
    };
    let report = match result {
        Ok(report) => report,
        Err(error) => {
            // Put the folder back even if the task could not start.
            view?;
            return Err(error);
        }
    };
    Ok(Outcome {
        done: report.done,
        problems: report.problems,
        stopped: report.stopped,
        view: view?,
    })
}

/// Puts a folder that could not be read again back as it was, noting any
/// operation left to finish.
fn keep_open(state: &App, mut open: Open) -> View {
    open.plan = None;
    open.deletion = None;
    if let Ok(journals) = Journal::list(&open.workspace.operations()) {
        open.pending = journals.iter().find(|j| j.interrupted).map(Operation::from);
    }
    let view = crate::view::build(&open);
    *lock(&state.open) = Some(open);
    view
}

fn failed(error: std::io::Error) -> String {
    format!("Stopped: {error}")
}

/// The plan the user confirmed, if it is still the one on hand.
fn runnable(plan: &Option<(u32, Plan)>, id: u32) -> Option<&Plan> {
    plan.as_ref()
        .filter(|(n, p)| *n == id && !p.moves.is_empty())
        .map(|(_, p)| p)
}

#[tauri::command]
pub async fn execute_plan(app: AppHandle, id: u32) -> Result<Outcome, String> {
    background(move || {
        // Check before reading the folder again, which would discard the plan.
        {
            let state = app.state::<App>();
            let guard = lock(&state.open);
            if guard.as_ref().and_then(|o| runnable(&o.plan, id)).is_none() {
                return Err("The preview is out of date. Open it again.".into());
            }
        }
        operate(app, |open, progress| move_plan(open, id, progress))
    })
    .await?
}

/// Moves the files of the plan previewed as `id`.
pub(crate) fn move_plan(open: &Open, id: u32, progress: &Progress) -> Result<Report, String> {
    // Checked again: the plan can change until the folder is taken.
    let plan = runnable(&open.plan, id).ok_or("The preview is out of date. Open it again.")?;
    let dir = open.workspace.operations();
    let _lock = organize::lock(&dir)
        .map_err(|_| "Another copy of PhotoGrouper is working on this folder.")?;
    let mut journal = Journal::create(
        &dir,
        &open.root,
        open.board.destination().map(Path::new),
        &open.board.saved(),
        &plan.moves,
    )
    .map_err(failed)?;
    organize::run(&RealFs, &mut journal, progress).map_err(failed)
}

#[tauri::command]
pub async fn history(app: AppHandle) -> Result<Vec<Operation>, String> {
    background(move || {
        let state = app.state::<App>();
        let dir = {
            let guard = lock(&state.open);
            guard
                .as_ref()
                .ok_or("No folder is open.")?
                .workspace
                .operations()
        };
        let journals = Journal::list(&dir).map_err(|e| e.to_string())?;
        Ok(journals.iter().map(Operation::from).collect())
    })
    .await?
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Task {
    Undo,
    Resume,
    Dismiss,
}

fn on_journal(app: AppHandle, id: String, task: Task) -> Result<Outcome, String> {
    operate(app, |open, progress| {
        journal_task(open, &id, task, progress)
    })
}

/// Undoes, resumes, or sets aside an operation from this folder's history.
pub(crate) fn journal_task(
    open: &Open,
    id: &str,
    task: Task,
    progress: &Progress,
) -> Result<Report, String> {
    let dir = open.workspace.operations();
    let _lock = organize::lock(&dir)
        .map_err(|_| "Another copy of PhotoGrouper is working on this folder.")?;
    // Matching against the list means the ID is never used as a path.
    let mut journal = Journal::list(&dir)
        .map_err(failed)?
        .into_iter()
        .find(|j| j.id == id)
        .ok_or("That operation is no longer in the history.")?;
    if journal.root != open.root
        && journal.root.to_string_lossy().to_lowercase()
            != open.root.to_string_lossy().to_lowercase()
    {
        return Err("That operation belongs to another folder.".into());
    }
    let report = match task {
        Task::Resume => organize::resume(&RealFs, &mut journal, progress),
        Task::Undo => {
            organize::reconcile(&RealFs, &mut journal, Both::Revert).and_then(|mut found| {
                let mut report = organize::undo(&RealFs, &mut journal, progress)?;
                found.problems.append(&mut report.problems);
                report.problems = found.problems;
                Ok(report)
            })
        }
        Task::Dismiss => organize::dismiss(&RealFs, &mut journal),
    }
    .map_err(failed)?;
    restore(&open.workspace, open, &journal)?;
    Ok(report)
}

fn restore(workspace: &Workspace, open: &Open, journal: &Journal) -> Result<(), String> {
    let Some(saved) = organize::names_to_restore(&open.board.saved(), journal) else {
        return Ok(());
    };
    workspace
        .save(&saved)
        .map_err(|e| format!("Files were put back, but group names could not be restored: {e}"))
}

#[tauri::command]
pub async fn undo_operation(app: AppHandle, id: String) -> Result<Outcome, String> {
    background(move || on_journal(app, id, Task::Undo)).await?
}

#[tauri::command]
pub async fn resume_operation(app: AppHandle, id: String) -> Result<Outcome, String> {
    background(move || on_journal(app, id, Task::Resume)).await?
}

#[tauri::command]
pub async fn dismiss_operation(app: AppHandle, id: String) -> Result<Outcome, String> {
    background(move || on_journal(app, id, Task::Dismiss)).await?
}

#[cfg(test)]
mod tests {
    use photogrouper_infra::plan::FileMove;

    use super::*;

    #[test]
    fn only_the_confirmed_plan_runs() {
        let mut plan = Plan::default();
        assert!(runnable(&Some((1, plan.clone())), 1).is_none(), "empty");
        plan.moves.push(FileMove {
            from: "a.jpg".into(),
            to: "b/a.jpg".into(),
            size: 1,
            modified: 1,
            set: 1,
        });
        let held = Some((2, plan));
        assert!(runnable(&held, 2).is_some());
        assert!(runnable(&held, 1).is_none(), "replaced by a newer preview");
        assert!(runnable(&None, 2).is_none());
    }
}
