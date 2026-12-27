//! The commands behind the interface, run on real files in temporary folders.
//! Each test reads what the web view would receive.

use std::{
    fs,
    path::PathBuf,
    sync::{Mutex, atomic::AtomicU32, atomic::Ordering::Relaxed},
};

use photogrouper_core::{
    board::{Board, Edit, Saved},
    model::GeoPoint,
};
use photogrouper_infra::{journal::Journal, library::Progress, organize::Report};
use serde::Serialize;
use serde_json::Value;
use tempfile::TempDir;

use crate::{
    App, change, deleting, duplicates, lock, make_edit,
    organizing::{self, Task},
    photos, read_folder, set_home,
};

#[allow(dead_code)]
#[path = "../../crates/photogrouper-infra/tests/common/mod.rs"]
mod common;
use common::{Exif, write_jpeg, write_mp4};

fn json(value: impl Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

/// Two days of three photos each, opened in the app.
struct Fixture {
    root: TempDir,
    _data: TempDir,
    app: App,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for day in [13, 20] {
            for minute in 0..3 {
                write_jpeg(
                    &root.path().join(format!("IMG_{day}_{minute}.jpg")),
                    &Exif {
                        model: Some("Pixel 9"),
                        taken: Some(&format!("2025:06:{day} 10:0{minute}:00")),
                        ..Default::default()
                    },
                );
            }
        }
        let data = tempfile::tempdir().unwrap();
        let app = App {
            data: data.path().into(),
            open: Mutex::new(None),
            scan: Mutex::new(None),
            generation: AtomicU32::new(0),
            launch_folder: Mutex::new(None),
        };
        let fixture = Self {
            root,
            _data: data,
            app,
        };
        fixture.reopen();
        fixture
    }

    fn reopen(&self) -> Value {
        let view = read_folder(
            &self.app,
            self.root.path().into(),
            true,
            &Progress::default(),
        );
        json(view.unwrap())
    }

    fn edit(&self, edit: Edit) -> Value {
        json(make_edit(&self.app, edit).unwrap())
    }

    /// Names the first group and marks it ready, returning the view.
    fn ready(&self) -> Value {
        let group = self.reopen()["groups"][0]["id"].as_u64().unwrap() as u32;
        self.edit(Edit::Rename {
            group,
            name: "Picnic".into(),
        });
        self.edit(Edit::SetReady { group, ready: true })
    }

    fn preview_move(&self) -> Value {
        json(organizing::preview_move(&self.app).unwrap())
    }

    /// Does what `operate` does around a task that moves files.
    fn operate(
        &self,
        work: impl FnOnce(&crate::Open) -> Result<Report, String>,
    ) -> Result<Value, String> {
        let open = lock(&self.app.open).take().unwrap();
        let result = work(&open);
        let view = read_folder(&self.app, open.root.clone(), true, &Progress::default());
        organizing::conclude(&self.app, open, result, view).map(json)
    }

    fn operation(&self) -> String {
        let dir = lock(&self.app.open)
            .as_ref()
            .unwrap()
            .workspace
            .operations();
        Journal::list(&dir).unwrap()[0].id.clone()
    }

    fn generation(&self) -> u32 {
        lock(&self.app.open).as_ref().unwrap().generation
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }
}

#[test]
fn saved_work_returns_when_the_folder_is_opened_again() {
    let fixture = Fixture::new();
    assert_eq!(fixture.reopen()["photoCount"], 6);
    fixture.ready();
    let view = fixture.reopen();
    assert_eq!(view["groups"][0]["name"], "Picnic");
    assert_eq!(view["groups"][0]["ready"], true);
    assert_eq!(view["saveError"], Value::Null);
}

#[test]
fn home_locations_cannot_be_set_by_the_web_view() {
    let fixture = Fixture::new();
    let refused = make_edit(&fixture.app, Edit::Homes { homes: Vec::new() });
    assert_eq!(refused.err().unwrap(), "Unsupported edit.");
}

#[test]
fn home_can_be_moved_on_the_map_but_stays_on_earth() {
    let fixture = Fixture::new();
    let homes = || {
        lock(&fixture.app.open)
            .as_ref()
            .unwrap()
            .board
            .homes()
            .to_vec()
    };
    for (lat, lon) in [
        (91.0, 0.0),
        (0.0, -181.0),
        (f64::NAN, 0.0),
        (0.0, f64::INFINITY),
    ] {
        let refused = set_home(&fixture.app, true, Some(GeoPoint { lat, lon }));
        assert!(refused.is_err(), "{lat} {lon}");
        assert!(homes().is_empty());
    }
    let chosen = GeoPoint {
        lat: 18.4,
        lon: -66.05,
    };
    let view = json(set_home(&fixture.app, true, Some(chosen)).unwrap());
    assert_eq!(view["home"]["set"], true);
    fixture.reopen();
    assert_eq!(homes(), [chosen]);

    // Skipping ignores wherever the pin was.
    set_home(&fixture.app, false, Some(chosen)).unwrap();
    assert!(homes().is_empty());
}

#[test]
fn a_move_runs_only_as_previewed_and_can_be_undone() {
    let fixture = Fixture::new();
    fixture.ready();
    let old = fixture.preview_move()["id"].as_u64().unwrap() as u32;
    // Any change discards the preview.
    change(&fixture.app, |_| Ok(())).unwrap();
    let refused = fixture.operate(|open| organizing::move_plan(open, old, &Progress::default()));
    assert!(refused.unwrap_err().contains("out of date"));

    let plan = fixture.preview_move();
    assert_eq!(
        (plan["photos"].as_u64(), &plan["problem"]),
        (Some(3), &Value::Null)
    );
    let id = plan["id"].as_u64().unwrap() as u32;
    let moved = fixture
        .operate(|open| organizing::move_plan(open, id, &Progress::default()))
        .unwrap();
    assert_eq!(moved["done"], 3);
    assert!(!fixture.file("IMG_13_0.jpg").exists());

    let operation = fixture.operation();
    let undone = fixture
        .operate(|open| {
            organizing::journal_task(open, &operation, Task::Undo, &Progress::default())
        })
        .unwrap();
    assert_eq!(undone["done"], 3);
    assert!(fixture.file("IMG_13_0.jpg").exists());
    assert_eq!(fixture.reopen()["groups"][0]["name"], "Picnic");
}

#[test]
fn an_unfinished_move_blocks_new_ones_until_it_is_resumed() {
    let fixture = Fixture::new();
    fixture.ready();
    let id = fixture.preview_move()["id"].as_u64().unwrap() as u32;
    let cancelled = Progress::default();
    cancelled.cancel.store(true, Relaxed);
    let outcome = fixture
        .operate(|open| organizing::move_plan(open, id, &cancelled))
        .unwrap();
    assert_eq!(outcome["stopped"], "Cancelled.");
    assert_ne!(outcome["view"]["pending"], Value::Null);

    let refusal = "Finish or set aside the interrupted operation first.";
    assert_eq!(
        organizing::preview_move(&fixture.app).err().unwrap(),
        refusal
    );
    assert_eq!(
        deleting::preview(&fixture.app, vec![0]).err().unwrap(),
        refusal
    );

    let operation = fixture.operation();
    let resumed = fixture
        .operate(|open| {
            organizing::journal_task(open, &operation, Task::Resume, &Progress::default())
        })
        .unwrap();
    assert_eq!(resumed["done"], 3);
    assert_eq!(resumed["view"]["pending"], Value::Null);
}

#[test]
fn an_operation_that_is_not_in_the_history_is_refused() {
    let fixture = Fixture::new();
    let refused = fixture.operate(|open| {
        organizing::journal_task(open, r"..\..\other", Task::Undo, &Progress::default())
    });
    assert!(refused.unwrap_err().contains("no longer in the history"));
}

#[test]
fn nothing_can_be_moved_into_the_app_data_folder() {
    let fixture = Fixture::new();
    fixture.ready();
    let data = fixture.app.data.to_string_lossy().into_owned();
    change(&fixture.app, |open| {
        open.board.set_destination(Some(data));
        Ok(())
    })
    .unwrap();
    let plan = fixture.preview_move();
    assert_ne!(plan["problem"], Value::Null);
    assert_eq!(plan["folders"], Value::Array(Vec::new()));
    let id = plan["id"].as_u64().unwrap() as u32;
    assert!(
        fixture
            .operate(|open| organizing::move_plan(open, id, &Progress::default()))
            .is_err()
    );
}

#[test]
fn a_folder_that_cannot_be_read_stays_open_only_after_stopping_early() {
    for stopped in [Some("The drive is gone.".to_string()), None] {
        let fixture = Fixture::new();
        let open = lock(&fixture.app.open).take().unwrap();
        let report = Report {
            stopped: stopped.clone(),
            ..Default::default()
        };
        let outcome = organizing::conclude(
            &fixture.app,
            open,
            Ok(report),
            Err("Could not read the folder".into()),
        );
        assert_eq!(outcome.is_ok(), stopped.is_some());
        assert_eq!(lock(&fixture.app.open).is_some(), stopped.is_some());
    }
}

#[test]
fn a_deletion_needs_its_own_preview_and_renumbers_the_photos() {
    let fixture = Fixture::new();
    for ids in [Vec::new(), vec![99]] {
        assert!(deleting::preview(&fixture.app, ids).is_err());
    }
    let preview = json(deleting::preview(&fixture.app, vec![0]).unwrap());
    assert_eq!(preview["photos"], 1);
    let id = preview["id"].as_u64().unwrap() as u32;
    let progress = Progress::default();
    assert!(deleting::confirm(&fixture.app, id + 1, true, &progress).is_err());

    let before = fixture.generation();
    let outcome = json(deleting::confirm(&fixture.app, id, true, &progress).unwrap());
    assert_eq!(
        (&outcome["done"], &outcome["view"]["photoCount"]),
        (&1.into(), &5.into())
    );
    assert!(!fixture.file("IMG_13_0.jpg").exists());
    // Old picture addresses must not now show other photos.
    assert!(fixture.generation() > before);
    // The same preview cannot be used twice.
    assert!(deleting::confirm(&fixture.app, id, true, &progress).is_err());
}

#[test]
fn identical_files_are_listed_by_id_and_path() {
    let fixture = Fixture::new();
    let copy = fs::read(fixture.file("IMG_13_0.jpg")).unwrap();
    fs::write(fixture.file("copy.jpg"), copy).unwrap();
    fixture.reopen();
    let found = json(duplicates::list(&fixture.app, &Progress::default()).unwrap());
    let paths: Vec<_> = found["sets"][0]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["copy.jpg", "IMG_13_0.jpg"]);
}

#[test]
fn picture_addresses_reach_only_photos_in_the_open_folder() {
    let fixture = Fixture::new();
    let now = fixture.generation();
    let found = |path: String| photos::locate(&fixture.app, &path).is_some();
    assert!(found(format!("thumb/{now}/0")));
    for path in [
        format!("thumb/{}/0", now + 1),
        format!("thumb/{now}/99"),
        format!("thumb/{now}/..%2Fsecret"),
        format!("thumb/{now}"),
        String::new(),
    ] {
        assert!(!found(path.clone()), "{path}");
    }
    let shown = photos::image(&fixture.app, &format!("full/{now}/0")).unwrap();
    assert_eq!(shown.1, fs::read(fixture.file("IMG_13_0.jpg")).unwrap());
}

#[test]
fn videos_are_served_in_the_parts_asked_for() {
    let fixture = Fixture::new();
    write_mp4(
        &fixture.file("clip.mp4"),
        1_749_848_400,
        "+18.4000-066.0500/",
    );
    let view = fixture.reopen();
    let video = view["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["photos"].as_array().unwrap())
        .find(|p| p["video"] == true)
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let now = fixture.generation();
    let path = format!("/video/{now}/{video}");
    let part = photos::video(&fixture.app, &path, Some("bytes=2-5"));
    assert_eq!(part.status(), 206);
    assert_eq!(
        part.body()[..],
        fs::read(fixture.file("clip.mp4")).unwrap()[2..=5]
    );
    // A photo is not a video.
    let other = photos::video(&fixture.app, &format!("/video/{now}/{}", video ^ 1), None);
    assert_eq!(other.status(), 404);

    // Online only: playing it would download it.
    {
        let mut guard = lock(&fixture.app.open);
        let open = guard.as_mut().unwrap();
        let mut all = open.board.photos().to_vec();
        all[video as usize].online_only = true;
        open.board = Board::new(all, &Saved::default());
    }
    assert!(photos::video_file(&fixture.app, now, video).is_none());
}

#[test]
fn byte_ranges_are_read_as_players_send_them() {
    let chunk = 4 * 1024 * 1024;
    assert_eq!(photos::span(None, 10), Some((0, 9)));
    assert_eq!(photos::span(Some("bytes=2-5"), 10), Some((2, 5)));
    assert_eq!(photos::span(Some("bytes=8-"), 10), Some((8, 9)));
    assert_eq!(photos::span(Some("bytes=-3"), 10), Some((7, 9)));
    assert_eq!(photos::span(Some("bytes=2-99"), 10), Some((2, 9)));
    assert_eq!(photos::span(Some("bytes=20-30"), 10), None);
    assert_eq!(photos::span(Some("bytes=x-y"), 10), None);
    assert_eq!(photos::span(None, 0), None);
    assert_eq!(
        photos::span(Some("bytes=0-"), 3 * chunk),
        Some((0, chunk - 1))
    );
}
