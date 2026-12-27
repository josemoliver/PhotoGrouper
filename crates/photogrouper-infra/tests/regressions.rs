//! Faults found by auditing the code that moves and deletes files.

use std::{
    cell::Cell,
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::Ordering::Relaxed,
};

use photogrouper_core::{
    board::{Saved, SavedGroup},
    model::{Photo, SourceKind},
    naming::Naming,
};
use photogrouper_infra::{
    delete,
    fsops::{FileSystem, RealFs, Stat},
    journal::{Journal, State},
    library::Progress,
    organize::{Both, dismiss, names_to_restore, reconcile, resume, run, undo},
    plan::{Plan, Selected, build},
};
use tempfile::TempDir;

type StatFault<'a> = Box<dyn Fn(&Path, Option<Stat>) -> io::Result<Option<Stat>> + 'a>;
type RemoveFault<'a> = Box<dyn Fn(&Path) -> io::Result<()> + 'a>;
type Moved<'a> = Box<dyn Fn(&Path) + 'a>;

/// The real file system, with the faults a test asks for.
#[derive(Default)]
struct Faulty<'a> {
    /// Moves report that they cross drives, so files are copied.
    cross_drive: bool,
    /// May change the answer about a path.
    stat: Option<StatFault<'a>>,
    /// Runs before a removal, and may make it fail.
    remove: Option<RemoveFault<'a>>,
    moved: Option<Moved<'a>>,
}

impl FileSystem for Faulty<'_> {
    fn stat(&self, path: &Path) -> io::Result<Option<Stat>> {
        let real = RealFs.stat(path)?;
        match &self.stat {
            Some(change) => change(path, real),
            None => Ok(real),
        }
    }
    fn hash(&self, path: &Path) -> io::Result<[u8; 32]> {
        RealFs.hash(path)
    }
    fn create_dir(&self, path: &Path) -> io::Result<()> {
        RealFs.create_dir(path)
    }
    fn move_file(&self, from: &Path, to: &Path) -> io::Result<()> {
        if self.cross_drive && !from.to_string_lossy().ends_with(".pg-partial") {
            return Err(io::ErrorKind::CrossesDevices.into());
        }
        RealFs.move_file(from, to)?;
        if let Some(moved) = &self.moved {
            moved(from);
        }
        Ok(())
    }
    fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        RealFs.copy_new(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        if let Some(before) = &self.remove {
            before(path)?;
        }
        RealFs.remove_file(path)
    }
    fn free_space(&self, folder: &Path) -> io::Result<u64> {
        RealFs.free_space(folder)
    }
    fn remove_empty_dir(&self, path: &Path) -> io::Result<()> {
        RealFs.remove_empty_dir(path)
    }
    fn recycle(&self, _: &Path) -> io::Result<()> {
        Err(io::Error::other("the drive stopped answering"))
    }
}

/// One photo with a sidecar.
struct Setup {
    root: TempDir,
    other: TempDir,
    data: TempDir,
    photos: Vec<Photo>,
}

impl Setup {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("a.jpg"), "picture").unwrap();
        fs::write(root.path().join("a.jpg.xmp"), "sidecar").unwrap();
        let photos = vec![Photo {
            id: 0,
            relative_path: "a.jpg".into(),
            size_bytes: 7,
            kind: SourceKind::Camera,
            time: None,
            location: None,
            device: None,
            companions: vec!["a.jpg.xmp".into()],
            online_only: false,
        }];
        let other = tempfile::tempdir().unwrap();
        fs::create_dir(other.path().join("dest")).unwrap();
        Self {
            root,
            other,
            data: tempfile::tempdir().unwrap(),
            photos,
        }
    }

    fn root(&self) -> &Path {
        self.root.path()
    }

    fn dest(&self) -> PathBuf {
        self.other.path().join("dest")
    }

    fn plan(&self, destination: &Path) -> Plan {
        let group = Selected {
            name: Some("Trip"),
            photos: self.photos.iter().collect(),
        };
        build(
            &RealFs,
            self.root(),
            destination,
            &[group],
            &Naming::default(),
        )
    }

    fn journal(&self, destination: Option<&Path>) -> Journal {
        let plan = self.plan(destination.unwrap_or(self.root()));
        Journal::create(
            self.data.path(),
            self.root(),
            destination,
            &Saved::default(),
            &plan.moves,
        )
        .unwrap()
    }

    fn reload(&self) -> Journal {
        Journal::list(self.data.path()).unwrap().remove(0)
    }
}

fn progress() -> Progress {
    Progress::default()
}

fn exists(root: &Path, names: &[&str]) -> Vec<bool> {
    names.iter().map(|n| root.join(n).exists()).collect()
}

#[test]
fn a_copy_is_kept_when_the_original_vanishes_before_it_is_removed() {
    let setup = Setup::new();
    let mut journal = setup.journal(None);
    let fs_ = Faulty {
        cross_drive: true,
        remove: Some(Box::new(|path| {
            if path == setup.root().join("a.jpg") {
                fs::remove_file(path)?;
            }
            Ok(())
        })),
        ..Default::default()
    };
    run(&fs_, &mut journal, &progress()).unwrap();
    assert_eq!(
        fs::read_to_string(setup.root().join("Trip/a.jpg")).unwrap(),
        "picture"
    );
}

#[test]
fn a_copy_is_removed_when_the_original_cannot_be() {
    let setup = Setup::new();
    let mut journal = setup.journal(None);
    let fs_ = Faulty {
        cross_drive: true,
        remove: Some(Box::new(|path| {
            if path == setup.root().join("a.jpg") {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(())
        })),
        ..Default::default()
    };
    run(&fs_, &mut journal, &progress()).unwrap();
    assert_eq!(
        exists(setup.root(), &["a.jpg", "Trip/a.jpg"]),
        [true, false]
    );
}

#[test]
fn a_move_that_may_be_in_both_places_stays_open_until_resumed() {
    let setup = Setup::new();
    let mut journal = setup.journal(None);
    // Neither file can be removed.
    let stuck = Faulty {
        cross_drive: true,
        remove: Some(Box::new(|_| Err(io::ErrorKind::PermissionDenied.into()))),
        ..Default::default()
    };
    let report = run(&stuck, &mut journal, &progress()).unwrap();
    assert!(report.stopped.is_some());
    let mut journal = setup.reload();
    assert!(journal.interrupted);
    assert_eq!(journal.states[0], State::Started);

    resume(&RealFs, &mut journal, &progress()).unwrap();
    assert_eq!(
        exists(setup.root(), &["a.jpg", "Trip/a.jpg"]),
        [false, true]
    );
}

#[test]
fn an_unplugged_destination_leaves_the_journal_as_it_was() {
    let setup = Setup::new();
    let dest = setup.dest();
    let mut journal = setup.journal(Some(&dest));
    // The app stopped after moving the photo but before recording it.
    journal.set(0, State::Started, None).unwrap();
    fs::create_dir(dest.join("Trip")).unwrap();
    RealFs
        .move_file(
            &setup.root().join("a.jpg"),
            &dest.join("Trip").join("a.jpg"),
        )
        .unwrap();
    let away = setup.other.path().join("unplugged");
    RealFs.move_file(&dest, &away).unwrap();

    assert!(reconcile(&RealFs, &mut journal, Both::Finish).is_err());
    assert!(undo(&RealFs, &mut journal, &progress()).is_err());
    assert_eq!(journal.states[0], State::Started);

    // Setting it aside still works, and a later undo finds the photo.
    dismiss(&RealFs, &mut journal).unwrap();
    let mut journal = setup.reload();
    assert!(!journal.interrupted);
    assert_eq!(journal.moved(), 1);
    RealFs.move_file(&away, &dest).unwrap();
    reconcile(&RealFs, &mut journal, Both::Revert).unwrap();
    undo(&RealFs, &mut journal, &progress()).unwrap();
    assert!(setup.root().join("a.jpg").exists());
}

#[test]
fn cancelling_does_not_separate_a_photo_from_its_companion() {
    let setup = Setup::new();
    let mut journal = setup.journal(None);
    let progress = progress();
    let fs_ = Faulty {
        moved: Some(Box::new(|_| progress.cancel.store(true, Relaxed))),
        ..Default::default()
    };
    run(&fs_, &mut journal, &progress).unwrap();
    assert_eq!(
        exists(setup.root(), &["Trip/a.jpg", "Trip/a.jpg.xmp"]),
        [true, true]
    );
}

#[test]
fn undo_keeps_a_set_together_when_one_file_cannot_go_back() {
    for occupied in ["a.jpg", "a.jpg.xmp"] {
        let setup = Setup::new();
        let mut journal = setup.journal(None);
        run(&RealFs, &mut journal, &progress()).unwrap();
        fs::write(setup.root().join(occupied), "someone else").unwrap();
        let report = undo(&RealFs, &mut journal, &progress()).unwrap();
        assert_eq!(report.done, 0, "{occupied}");
        assert_eq!(report.problems.len(), 2);
        assert_eq!(
            exists(setup.root(), &["Trip/a.jpg", "Trip/a.jpg.xmp"]),
            [true, true]
        );
    }
}

#[test]
fn undo_returns_a_photo_whose_companion_has_since_gone() {
    let setup = Setup::new();
    let mut journal = setup.journal(None);
    run(&RealFs, &mut journal, &progress()).unwrap();
    fs::remove_file(setup.root().join("Trip/a.jpg.xmp")).unwrap();
    let report = undo(&RealFs, &mut journal, &progress()).unwrap();
    assert_eq!(report.done, 1);
    assert!(setup.root().join("a.jpg").exists());
}

#[test]
fn undo_does_not_go_through_a_folder_that_became_a_link() {
    let setup = Setup::new();
    let mut journal = setup.journal(None);
    run(&RealFs, &mut journal, &progress()).unwrap();
    let fs_ = Faulty {
        stat: Some(Box::new(|path, real| {
            Ok(real.map(|s| Stat {
                is_link: path == setup.root().join("Trip"),
                ..s
            }))
        })),
        ..Default::default()
    };
    let report = undo(&fs_, &mut journal, &progress()).unwrap();
    assert_eq!(report.done, 0);
    assert!(setup.root().join("Trip/a.jpg").exists());
}

#[test]
fn a_file_that_has_gone_online_only_is_not_copied() {
    let setup = Setup::new();
    let mut journal = setup.journal(None);
    let fs_ = Faulty {
        cross_drive: true,
        stat: Some(Box::new(|path, real| {
            Ok(real.map(|s| Stat {
                online_only: path == setup.root().join("a.jpg"),
                ..s
            }))
        })),
        ..Default::default()
    };
    let report = run(&fs_, &mut journal, &progress()).unwrap();
    assert_eq!(report.done, 0);
    assert_eq!(
        exists(setup.root(), &["a.jpg", "Trip/a.jpg"]),
        [true, false]
    );
}

#[test]
fn group_names_return_after_an_interrupted_undo_is_resumed() {
    let setup = Setup::new();
    let saved = Saved {
        groups: vec![SavedGroup {
            name: Some("Trip".into()),
            manual: false,
            ready: true,
            photos: vec![("a.jpg".into(), 7)],
        }],
        ..Saved::default()
    };
    let plan = setup.plan(setup.root());
    let mut journal =
        Journal::create(setup.data.path(), setup.root(), None, &saved, &plan.moves).unwrap();
    run(&RealFs, &mut journal, &progress()).unwrap();
    assert!(names_to_restore(&Saved::default(), &journal).is_none());

    let cancelled = progress();
    cancelled.cancel.store(true, Relaxed);
    undo(&RealFs, &mut journal, &cancelled).unwrap();
    let mut journal = setup.reload();
    resume(&RealFs, &mut journal, &progress()).unwrap();
    let restored = names_to_restore(&Saved::default(), &journal).unwrap();
    assert_eq!(restored.groups[0].name.as_deref(), Some("Trip"));
}

#[test]
fn a_damaged_plan_is_refused_but_a_cut_line_after_it_is_not() {
    let setup = Setup::new();
    let journal = setup.journal(None);
    let file = setup.data.path().join(format!("{}.jsonl", journal.id));
    let text = fs::read_to_string(&file).unwrap();

    fs::write(&file, format!("{text}\n{{\"record\":\"sta")).unwrap();
    assert_eq!(setup.reload().moves.len(), 2);

    let damaged = text.replacen("\"record\":\"plan\"", "\"record\":\"pl", 1);
    fs::write(&file, damaged).unwrap();
    let error = Journal::list(setup.data.path()).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn a_file_that_cannot_be_checked_after_a_failed_delete_stays_listed() {
    let setup = Setup::new();
    let plan = delete::plan(&RealFs, setup.root(), &setup.photos, &BTreeSet::from([0]));
    let calls = Cell::new(0);
    // The check before deleting works; the one after the failure does not.
    let fs_ = Faulty {
        stat: Some(Box::new(|path, real| {
            if path == setup.root().join("a.jpg") {
                calls.set(calls.get() + 1);
                if calls.get() > 1 {
                    return Err(io::Error::other("device not ready"));
                }
            }
            Ok(real)
        })),
        ..Default::default()
    };
    let log = setup.data.path().join("log");
    let done = delete::run(&fs_, setup.root(), &plan, false, &log, &progress());
    assert!(done.photos.is_empty());
    assert_eq!(done.problems.len(), 1);
}

#[test]
fn a_source_drive_that_goes_stops_the_move_so_it_can_be_resumed() {
    let setup = Setup::new();
    let dest = setup.dest();
    let away = setup.other.path().join("unplugged");
    let mut journal = setup.journal(Some(&dest));
    // The drive goes once the photo has moved, before its sidecar.
    let fs_ = Faulty {
        moved: Some(Box::new(|_| RealFs.move_file(setup.root(), &away).unwrap())),
        ..Default::default()
    };
    let report = run(&fs_, &mut journal, &progress()).unwrap();
    assert_eq!(report.done, 1);
    assert!(report.stopped.unwrap().contains("not available"));
    assert!(report.problems.is_empty());
    let mut journal = setup.reload();
    assert!(journal.interrupted);
    assert_eq!(journal.states, [State::Completed, State::Planned]);

    RealFs.move_file(&away, setup.root()).unwrap();
    let report = resume(&RealFs, &mut journal, &progress()).unwrap();
    assert!(report.stopped.is_none());
    assert_eq!(
        exists(&dest, &["Trip/a.jpg", "Trip/a.jpg.xmp"]),
        [true, true]
    );
}

#[test]
fn a_drive_that_goes_during_an_undo_leaves_it_to_be_resumed() {
    let setup = Setup::new();
    let dest = setup.dest();
    let away = setup.other.path().join("unplugged");
    let mut journal = setup.journal(Some(&dest));
    run(&RealFs, &mut journal, &progress()).unwrap();
    let fs_ = Faulty {
        moved: Some(Box::new(|_| RealFs.move_file(setup.root(), &away).unwrap())),
        ..Default::default()
    };
    let report = undo(&fs_, &mut journal, &progress()).unwrap();
    assert!(report.stopped.unwrap().contains("not available"));
    let mut journal = setup.reload();
    assert!(journal.interrupted);

    RealFs.move_file(&away, setup.root()).unwrap();
    resume(&RealFs, &mut journal, &progress()).unwrap();
    assert_eq!(exists(setup.root(), &["a.jpg", "a.jpg.xmp"]), [true, true]);
}

#[test]
fn files_that_seem_gone_because_the_drive_is_are_not_blamed_on_changes() {
    let setup = Setup::new();
    let dest = setup.dest();
    let mut journal = setup.journal(Some(&dest));
    run(&RealFs, &mut journal, &progress()).unwrap();
    // The destination answers once, then nothing on it can be seen.
    let gone = Cell::new(false);
    let fs_ = Faulty {
        stat: Some(Box::new(|path, real| {
            if path.starts_with(&dest) && gone.get() {
                return Ok(None);
            }
            gone.set(gone.get() || path == dest);
            Ok(real)
        })),
        ..Default::default()
    };
    let report = undo(&fs_, &mut journal, &progress()).unwrap();
    assert!(report.stopped.unwrap().contains("not available"));
    assert!(report.problems.is_empty());
    assert!(setup.reload().interrupted);
}
