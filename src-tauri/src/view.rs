//! What the web view is told. File names appear for display; full paths do not.

use photogrouper_core::{
    board::{Group, GroupKind},
    cluster::{Confidence, Reason},
    companion::is_video,
    naming::{Naming, date_span, folder_path},
};
use serde::Serialize;

use crate::{Open, organizing::Operation};

const MAX_ERRORS: usize = 200;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    folder: String,
    generation: u32,
    sensitivity: u8,
    can_undo: bool,
    can_redo: bool,
    home: Home,
    photo_count: usize,
    video_count: usize,
    located_count: usize,
    online_only_count: usize,
    ignored_count: usize,
    errors: Vec<String>,
    save_error: Option<String>,
    groups: Vec<GroupView>,
    naming: Naming,
    /// The chosen destination, for display only.
    destination: Option<String>,
    pending: Option<Operation>,
}

#[derive(Serialize)]
struct Home {
    /// The question to put to the user, if it has not been answered.
    ask: Option<Proposal>,
    set: bool,
}

#[derive(Serialize)]
struct Proposal {
    lat: f64,
    lon: f64,
    days: usize,
}

#[derive(Serialize)]
struct GroupView {
    id: u32,
    kind: GroupKind,
    name: Option<String>,
    /// Used for the folder while `name` is empty.
    suggested: Option<String>,
    /// Where the photos will go, under the destination. Not for trays.
    folder: Option<String>,
    locked: bool,
    ready: bool,
    confidence: Confidence,
    reasons: Vec<String>,
    photos: Vec<PhotoView>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PhotoView {
    id: u32,
    name: String,
    /// `YYYY-MM-DD`, local to where the photo was taken.
    date: Option<String>,
    time: Option<String>,
    excluded: bool,
    online_only: bool,
    located: bool,
    video: bool,
}

pub fn build(open: &Open) -> View {
    let board = &open.board;
    let photos = board.photos();
    let group = |g: &Group| GroupView {
        id: g.id,
        kind: g.kind,
        name: g.name.clone(),
        suggested: open.suggested_name(g),
        folder: (!g.kind.is_tray()).then(|| {
            let naming = board.naming();
            let included = g.photos.iter().filter(|&&id| !board.is_excluded(id));
            let span = date_span(included.map(|&id| &photos[id as usize]), &naming);
            let suggested = open.suggested_name(g);
            folder_path(g.name.as_deref().or(suggested.as_deref()), span, &naming)
        }),
        locked: g.locked,
        ready: g.ready,
        confidence: g.confidence,
        reasons: g.reasons.iter().map(|&r| describe(r)).collect(),
        photos: g
            .photos
            .iter()
            .map(|&id| {
                let p = &photos[id as usize];
                PhotoView {
                    id,
                    name: p
                        .relative_path
                        .rsplit('/')
                        .next()
                        .unwrap_or_default()
                        .to_string(),
                    date: p.time.map(|t| t.local.date().to_string()),
                    time: p.time.map(|t| t.local.strftime("%H:%M").to_string()),
                    excluded: board.is_excluded(id),
                    online_only: p.online_only,
                    located: p.location.is_some(),
                    video: is_video(&p.relative_path),
                }
            })
            .collect(),
    };
    View {
        folder: open
            .root
            .file_name()
            .unwrap_or(open.root.as_os_str())
            .to_string_lossy()
            .into_owned(),
        generation: open.generation,
        sensitivity: board.sensitivity(),
        can_undo: board.can_undo(),
        can_redo: board.can_redo(),
        home: Home {
            ask: open
                .proposed_home
                .filter(|_| !board.homes_answered())
                .map(|(p, days)| Proposal {
                    lat: p.lat,
                    lon: p.lon,
                    days,
                }),
            set: !board.homes().is_empty(),
        },
        photo_count: photos.len(),
        video_count: photos.iter().filter(|p| is_video(&p.relative_path)).count(),
        located_count: photos.iter().filter(|p| p.location.is_some()).count(),
        online_only_count: photos.iter().filter(|p| p.online_only).count(),
        ignored_count: open.ignored,
        errors: open
            .errors
            .iter()
            .take(MAX_ERRORS)
            .map(|(path, error)| format!("{path}: {error}"))
            .collect(),
        save_error: open.save_error.clone(),
        groups: board.groups().iter().map(group).collect(),
        naming: board.naming(),
        destination: board.destination().map(str::to_string),
        pending: open.pending.clone(),
    }
}

fn describe(reason: Reason) -> String {
    match reason {
        Reason::CloseBoundary => "Where this group starts or ends was a close call".into(),
        Reason::FewLocations { located, total } => {
            format!("Only {located} of {total} photos have a location")
        }
        Reason::WeakTimes => "Some dates come from file names".into(),
        Reason::VerySmall => "Very few photos".into(),
        Reason::LongSpan => "Covers more than two weeks".into(),
        Reason::ImpossibleTravel => "Locations and times conflict; check the camera clock".into(),
    }
}
