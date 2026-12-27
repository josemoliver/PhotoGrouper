//! Listing identical copies. Removing any goes through `deleting`, with its own
//! preview and confirmation.

use std::io;

use photogrouper_infra::{duplicates::find, fsops::RealFs, library::Progress};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::{App, background, lock, with_progress};

#[derive(Serialize)]
pub struct Copy {
    id: u32,
    /// Relative to the opened folder.
    path: String,
    /// Sidecar, RAW, and other files that would be deleted with it.
    companions: usize,
}

#[derive(Serialize)]
pub struct DuplicatesView {
    sets: Vec<Vec<Copy>>,
    unchecked: Vec<(String, String)>,
}

#[tauri::command]
pub async fn find_duplicates(app: AppHandle) -> Result<DuplicatesView, String> {
    background(move || with_progress(&app, |progress| list(&app.state::<App>(), progress))).await?
}

pub(crate) fn list(state: &App, progress: &Progress) -> Result<DuplicatesView, String> {
    let guard = lock(&state.open);
    let open = guard.as_ref().ok_or("No folder is open.")?;
    let photos = open.board.photos();
    let found = find(&RealFs, &open.root, photos, progress).map_err(|e| match e.kind() {
        io::ErrorKind::Interrupted => "Cancelled.".to_string(),
        _ => format!("Could not compare the files: {e}"),
    })?;
    let copy = |id: u32| {
        let photo = &photos[id as usize];
        Copy {
            id,
            path: photo.relative_path.clone(),
            companions: photo.companions.len(),
        }
    };
    Ok(DuplicatesView {
        sets: found
            .sets
            .into_iter()
            .map(|set| set.into_iter().map(copy).collect())
            .collect(),
        unchecked: found.unchecked,
    })
}
