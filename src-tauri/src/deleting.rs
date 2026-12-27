//! Deleting selected photos. As with moving, the web view sends IDs and gets a
//! preview, and only that preview can then be carried out.

use std::{collections::BTreeSet, sync::atomic::Ordering::Relaxed};

use photogrouper_core::companion::is_video;
use photogrouper_infra::{
    delete::{self, Deleted},
    fsops::RealFs,
    gazetteer::nearest,
    library::Progress,
    organize,
    sync::{containing, sync_folders},
};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::{App, Open, background, lock, view, view::View, with_progress};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteView {
    id: u32,
    photos: usize,
    videos: usize,
    /// Every file that would go.
    files: Vec<String>,
    blocked: Vec<(String, String)>,
    kept: Vec<String>,
    /// The service that would also remove them elsewhere.
    synced_by: Option<String>,
}

#[derive(Serialize)]
pub struct DeleteOutcome {
    done: usize,
    problems: Vec<(String, String)>,
    stopped: Option<String>,
    view: View,
}

#[tauri::command]
pub async fn delete_preview(app: AppHandle, ids: Vec<u32>) -> Result<DeleteView, String> {
    background(move || preview(&app.state::<App>(), ids)).await?
}

pub(crate) fn preview(state: &App, ids: Vec<u32>) -> Result<DeleteView, String> {
    let mut guard = lock(&state.open);
    let open = guard.as_mut().ok_or("No folder is open.")?;
    if open.pending.is_some() {
        return Err("Finish or set aside the interrupted operation first.".into());
    }
    let chosen: BTreeSet<u32> = ids.into_iter().collect();
    let photos = open.board.photos();
    if chosen.is_empty() || chosen.iter().any(|&id| id as usize >= photos.len()) {
        return Err("Photo not found.".into());
    }
    let plan = delete::plan(&RealFs, &open.root, photos, &chosen);
    let going: BTreeSet<u32> = plan.files.iter().map(|f| f.photo).collect();
    let videos = going
        .iter()
        .filter(|&&id| is_video(&photos[id as usize].relative_path))
        .count();
    open.plans_made += 1;
    let preview = DeleteView {
        id: open.plans_made,
        photos: going.len(),
        videos,
        files: plan.files.iter().map(|f| f.path.clone()).collect(),
        blocked: plan.blocked.clone(),
        kept: plan.kept.clone(),
        synced_by: containing(&sync_folders(), &open.root).map(|f| f.service.clone()),
    };
    open.deletion = Some((open.plans_made, plan));
    Ok(preview)
}

/// Drops the deleted photos without reading the whole folder again.
fn forget(state: &App, open: &mut Open, deleted: &Deleted) {
    if deleted.photos.is_empty() {
        return;
    }
    open.board = open.board.without(&deleted.photos);
    open.places = open
        .board
        .photos()
        .iter()
        .map(|p| p.location.and_then(nearest))
        .collect();
    // IDs now mean other photos, so their image addresses must change too.
    open.generation = state.generation.fetch_add(1, Relaxed) + 1;
    open.save();
}

#[tauri::command]
pub async fn delete_files(
    app: AppHandle,
    id: u32,
    permanent: bool,
) -> Result<DeleteOutcome, String> {
    background(move || {
        with_progress(&app, |progress| {
            confirm(&app.state::<App>(), id, permanent, progress)
        })
    })
    .await?
}

/// Carries out the deletion previewed as `id`.
pub(crate) fn confirm(
    state: &App,
    id: u32,
    permanent: bool,
    progress: &Progress,
) -> Result<DeleteOutcome, String> {
    let mut guard = lock(&state.open);
    let open = guard.as_mut().ok_or("No folder is open.")?;
    let out_of_date = "The preview is out of date. Open it again.";
    let (_, plan) = open
        .deletion
        .take_if(|(n, _)| *n == id)
        .ok_or(out_of_date)?;
    let dir = open.workspace.operations();
    let _lock = organize::lock(&dir)
        .map_err(|_| "Another copy of PhotoGrouper is working on this folder.")?;
    open.plan = None;
    let deleted = delete::run(
        &RealFs,
        &open.root,
        &plan,
        permanent,
        &open.workspace.deletions(),
        progress,
    );
    forget(state, open, &deleted);
    Ok(DeleteOutcome {
        done: deleted.files,
        problems: deleted.problems,
        stopped: deleted.stopped,
        view: view::build(open),
    })
}
