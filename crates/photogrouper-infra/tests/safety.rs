//! The refusals and failures that keep photos safe: bad copies, online-only
//! files, unusable destinations, interrupted deletions, and a second copy of
//! the app.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::Ordering::Relaxed,
};

use photogrouper_core::{
    board::Saved,
    model::{Photo, SourceKind},
    naming::Naming,
};
use photogrouper_infra::{
    delete::{self, DeletePlan},
    fsops::{FileSystem, RealFs, Stat},
    journal::Journal,
    library::Progress,
    organize::{lock, run},
    plan::{Plan, Selected, build, destination_problem},
};
use tempfile::TempDir;

/// The real file system, with the faults a test asks for.
#[derive(Default)]
struct Fake<'a> {
    /// Moves report that they cross drives, and the copy comes out wrong.
    bad_copy: bool,
    /// These paths report that they exist only in the cloud.
    online: Vec<PathBuf>,
    /// This path reports that it is a junction.
    link: Option<PathBuf>,
    /// Answers for a drive that is not there: nothing on it exists.
    far: Option<PathBuf>,
    free: Option<u64>,
    recycled: RefCell<Vec<PathBuf>>,
    removed: RefCell<Vec<PathBuf>>,
    after_remove: Option<Box<dyn Fn() + 'a>>,
}

impl FileSystem for Fake<'_> {
    fn stat(&self, path: &Path) -> io::Result<Option<Stat>> {
        if self.far.as_ref().is_some_and(|far| path.starts_with(far)) {
            return Ok(None);
        }
        Ok(RealFs.stat(path)?.map(|s| Stat {
            online_only: self.online.iter().any(|p| p == path),
            is_link: self.link.as_deref() == Some(path),
            ..s
        }))
    }
    fn hash(&self, path: &Path) -> io::Result<[u8; 32]> {
        RealFs.hash(path)
    }
    fn create_dir(&self, path: &Path) -> io::Result<()> {
        RealFs.create_dir(path)
    }
    fn move_file(&self, from: &Path, to: &Path) -> io::Result<()> {
        if self.bad_copy && !from.to_string_lossy().ends_with(".pg-partial") {
            return Err(io::ErrorKind::CrossesDevices.into());
        }
        RealFs.move_file(from, to)
    }
    fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        if self.bad_copy {
            // The right size, the wrong content.
            let size = fs::metadata(from)?.len() as usize;
            return fs::write(to, vec![b'?'; size]);
        }
        RealFs.copy_new(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        RealFs.remove_file(path)?;
        self.removed.borrow_mut().push(path.into());
        if let Some(after) = &self.after_remove {
            after();
        }
        Ok(())
    }
    fn free_space(&self, _: &Path) -> io::Result<u64> {
        self.free.ok_or_else(|| io::Error::other("no answer"))
    }
    fn remove_empty_dir(&self, path: &Path) -> io::Result<()> {
        RealFs.remove_empty_dir(path)
    }
    fn recycle(&self, path: &Path) -> io::Result<()> {
        self.recycled.borrow_mut().push(path.into());
        Ok(())
    }
}

/// `a.jpg` with a sidecar, and `b.jpg`.
struct Setup {
    root: TempDir,
    data: TempDir,
    photos: Vec<Photo>,
}

impl Setup {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("a.jpg"), "picture").unwrap();
        fs::write(root.path().join("a.jpg.xmp"), "sidecar").unwrap();
        fs::write(root.path().join("b.jpg"), "another").unwrap();
        let photo = |id, name: &str, companions| Photo {
            id,
            relative_path: name.into(),
            size_bytes: 7,
            kind: SourceKind::Camera,
            time: None,
            location: None,
            device: None,
            companions,
            online_only: false,
        };
        Self {
            root,
            data: tempfile::tempdir().unwrap(),
            photos: vec![
                photo(0, "a.jpg", vec!["a.jpg.xmp".into()]),
                photo(1, "b.jpg", Vec::new()),
            ],
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn all_present(&self) -> bool {
        ["a.jpg", "a.jpg.xmp", "b.jpg"]
            .iter()
            .all(|n| self.path(n).exists())
    }

    fn plan(&self, fs_: &impl FileSystem, destination: &Path) -> Plan {
        let group = Selected {
            name: Some("Trip"),
            photos: self.photos.iter().collect(),
        };
        build(
            fs_,
            self.root.path(),
            destination,
            &[group],
            &Naming::default(),
        )
    }

    fn deletion(&self, fs_: &impl FileSystem) -> DeletePlan {
        delete::plan(fs_, self.root.path(), &self.photos, &BTreeSet::from([0, 1]))
    }

    fn log(&self) -> PathBuf {
        self.data.path().join("deletions.log")
    }
}

#[test]
fn an_original_is_kept_when_its_copy_on_another_drive_is_wrong() {
    let setup = Setup::new();
    let plan = setup.plan(&RealFs, setup.root.path());
    let mut journal = Journal::create(
        setup.data.path(),
        setup.root.path(),
        None,
        &Saved::default(),
        &plan.moves,
    )
    .unwrap();
    let fs_ = Fake {
        bad_copy: true,
        ..Default::default()
    };
    let report = run(&fs_, &mut journal, &Progress::default()).unwrap();

    assert_eq!(report.done, 0);
    assert!(
        report
            .problems
            .iter()
            .any(|(_, why)| why == "the copy did not match the original"),
        "{:?}",
        report.problems
    );
    assert_eq!(fs::read_to_string(setup.path("a.jpg")).unwrap(), "picture");
    assert!(setup.all_present());
    // Neither the bad copy nor its unfinished file is left.
    assert_eq!(fs::read_dir(setup.path("Trip")).map_or(0, |d| d.count()), 0);
}

#[test]
fn online_only_files_are_refused_by_both_previews() {
    for name in ["a.jpg", "a.jpg.xmp"] {
        let setup = Setup::new();
        let fs_ = Fake {
            online: vec![setup.path(name)],
            ..Default::default()
        };
        // The photo and its sidecar stay together; the other photo is free to go.
        let plan = setup.plan(&fs_, setup.root.path());
        assert_eq!(plan.blocked.len(), 1, "{name}");
        assert_eq!(plan.blocked[0].0, "a.jpg");
        assert!(plan.blocked[0].1.contains("Online only"));
        assert_eq!(plan.moves.len(), 1);

        let deletion = setup.deletion(&fs_);
        assert_eq!(deletion.blocked.len(), 1);
        assert!(deletion.blocked[0].1.contains("online only"));
        assert_eq!(deletion.files.len(), 1);
    }

    // Known to be online only when the folder was read.
    let mut setup = Setup::new();
    setup.photos[0].online_only = true;
    assert_eq!(setup.plan(&RealFs, setup.root.path()).blocked.len(), 1);
}

#[test]
fn a_file_that_goes_online_only_after_the_preview_is_not_deleted() {
    let setup = Setup::new();
    let plan = setup.deletion(&RealFs);
    let fs_ = Fake {
        online: vec![setup.path("a.jpg")],
        ..Default::default()
    };
    let done = delete::run(
        &fs_,
        setup.root.path(),
        &plan,
        true,
        &setup.log(),
        &Progress::default(),
    );
    assert_eq!(done.photos, BTreeSet::from([1]));
    assert!(setup.path("a.jpg").exists() && setup.path("a.jpg.xmp").exists());
}

#[test]
fn unusable_destinations_are_refused() {
    let windows = tempfile::tempdir().unwrap();
    let inside = windows.path().join("Photos");
    fs::create_dir(&inside).unwrap();
    let forbidden = [windows.path().to_path_buf()];
    let shouted = PathBuf::from(inside.to_string_lossy().to_uppercase());
    for path in [windows.path(), inside.as_path(), shouted.as_path()] {
        let problem = destination_problem(&RealFs, path, &forbidden).unwrap();
        assert!(problem.contains("belongs to Windows"), "{problem}");
    }

    let other = tempfile::tempdir().unwrap();
    assert_eq!(destination_problem(&RealFs, other.path(), &forbidden), None);
    let file = other.path().join("file");
    fs::write(&file, "x").unwrap();
    for path in [file, other.path().join("missing")] {
        let problem = destination_problem(&RealFs, &path, &forbidden).unwrap();
        assert!(problem.contains("not available"), "{problem}");
    }
}

#[test]
fn a_full_or_silent_drive_stops_the_plan() {
    let setup = Setup::new();
    let far = PathBuf::from(r"Q:\far");
    let plan = |free| {
        let fs_ = Fake {
            far: Some(far.clone()),
            free,
            ..Default::default()
        };
        setup.plan(&fs_, &far)
    };
    assert!(
        plan(Some(1000))
            .problem
            .unwrap()
            .contains("Not enough space")
    );
    assert!(
        plan(None)
            .problem
            .unwrap()
            .contains("Cannot check free space")
    );
    let roomy = plan(Some(u64::MAX));
    assert_eq!(roomy.problem, None);
    assert_eq!(roomy.copy_bytes, Some(21));
}

#[test]
fn a_group_folder_that_is_a_link_receives_nothing() {
    let setup = Setup::new();
    fs::create_dir(setup.path("Trip")).unwrap();
    let fs_ = Fake {
        link: Some(setup.path("Trip")),
        ..Default::default()
    };
    let plan = setup.plan(&fs_, setup.root.path());
    assert!(plan.moves.is_empty());
    assert_eq!(plan.blocked.len(), 2);
}

#[test]
fn deleting_to_the_recycle_bin_never_erases() {
    let setup = Setup::new();
    let fs_ = Fake::default();
    let plan = setup.deletion(&fs_);
    let done = delete::run(
        &fs_,
        setup.root.path(),
        &plan,
        false,
        &setup.log(),
        &Progress::default(),
    );
    assert_eq!(done.files, 3);
    assert_eq!(fs_.recycled.borrow().len(), 3);
    assert!(fs_.removed.borrow().is_empty());
}

#[test]
fn cancelling_a_deletion_stops_between_photos() {
    let setup = Setup::new();
    let progress = Progress::default();
    let fs_ = Fake {
        after_remove: Some(Box::new(|| progress.cancel.store(true, Relaxed))),
        ..Default::default()
    };
    let plan = setup.deletion(&fs_);
    let done = delete::run(
        &fs_,
        setup.root.path(),
        &plan,
        true,
        &setup.log(),
        &progress,
    );
    assert_eq!(done.stopped.as_deref(), Some("Cancelled."));
    // The first photo went with its sidecar; the second was not touched.
    assert_eq!(done.photos, BTreeSet::from([0]));
    assert!(!setup.path("a.jpg.xmp").exists() && setup.path("b.jpg").exists());
}

#[test]
fn a_file_gone_before_deleting_is_reported_and_its_sidecar_kept() {
    let setup = Setup::new();
    let plan = setup.deletion(&RealFs);
    fs::remove_file(setup.path("a.jpg")).unwrap();
    let done = delete::run(
        &RealFs,
        setup.root.path(),
        &plan,
        true,
        &setup.log(),
        &Progress::default(),
    );
    assert_eq!(done.problems, [("a.jpg".into(), "no longer there".into())]);
    assert_eq!(done.photos, BTreeSet::from([1]));
    assert!(setup.path("a.jpg.xmp").exists());
}

#[test]
fn nothing_is_deleted_if_it_cannot_be_recorded() {
    let setup = Setup::new();
    let plan = setup.deletion(&RealFs);
    // A folder stands where the log should be written.
    fs::create_dir(setup.log()).unwrap();
    let done = delete::run(
        &RealFs,
        setup.root.path(),
        &plan,
        true,
        &setup.log(),
        &Progress::default(),
    );
    assert!(done.stopped.unwrap().contains("could not be recorded"));
    assert_eq!(done.files, 0);
    assert!(setup.all_present());
}

#[test]
fn only_one_copy_of_the_app_can_move_files_in_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let first = lock(dir.path()).unwrap();
    assert!(lock(dir.path()).is_err());
    drop(first);
    assert!(lock(dir.path()).is_ok());
}
