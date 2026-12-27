//! The safety criteria of spec section 11.6, on real files in temporary
//! folders.

use std::{
    cell::Cell,
    collections::BTreeMap,
    fs, io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
};

use photogrouper_core::{board::Saved, model::Photo, model::SourceKind, naming::Naming};
use photogrouper_infra::{
    fsops::{FileSystem, RealFs, Stat, same_volume},
    journal::Journal,
    library::Progress,
    organize::{Both, Report, organized_folders, reconcile, resume, run, undo},
    plan::{Plan, Selected, build},
};
use tempfile::TempDir;

/// Every file under `dir` with its content.
fn contents(dir: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                out.insert(name.replace('\\', "/"), fs::read_to_string(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn sorted_values(files: &BTreeMap<String, String>) -> Vec<String> {
    let mut values: Vec<_> = files.values().cloned().collect();
    values.sort();
    values
}

struct Setup {
    photos_dir: TempDir,
    data: TempDir,
    photos: Vec<Photo>,
}

impl Setup {
    /// Three photos; the first has a companion.
    fn new() -> Self {
        let photos_dir = tempfile::tempdir().unwrap();
        let mut photos = Vec::new();
        for (id, name) in ["a.jpg", "b.jpg", "sub/a.jpg"].into_iter().enumerate() {
            let path = photos_dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let content = format!("photo {id}");
            fs::write(&path, &content).unwrap();
            photos.push(Photo {
                id: id as u32,
                relative_path: name.into(),
                size_bytes: content.len() as u64,
                kind: SourceKind::Camera,
                time: None,
                location: None,
                device: None,
                companions: Vec::new(),
                online_only: false,
            });
        }
        fs::write(photos_dir.path().join("a.jpg.xmp"), "sidecar").unwrap();
        photos[0].companions = vec!["a.jpg.xmp".into()];
        Self {
            photos_dir,
            data: tempfile::tempdir().unwrap(),
            photos,
        }
    }

    fn root(&self) -> &Path {
        self.photos_dir.path()
    }

    fn plan(&self) -> Plan {
        let group = Selected {
            name: Some("Trip"),
            photos: self.photos.iter().collect(),
        };
        build(
            &RealFs,
            self.root(),
            self.root(),
            &[group],
            &Naming::default(),
        )
    }

    fn journal(&self, plan: &Plan) -> Journal {
        Journal::create(
            self.data.path(),
            self.root(),
            None,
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

#[test]
fn a_preview_changes_nothing() {
    let setup = Setup::new();
    let before = contents(setup.root());
    let plan = setup.plan();
    assert_eq!(plan.moves.len(), 4);
    assert_eq!(contents(setup.root()), before);
    assert_eq!(fs::read_dir(setup.root()).unwrap().count(), 4);
}

#[test]
fn two_photos_with_one_name_both_arrive_and_companions_follow() {
    let setup = Setup::new();
    let plan = setup.plan();
    let targets: Vec<_> = plan.moves.iter().map(|m| m.to.as_str()).collect();
    assert_eq!(
        targets,
        [
            "Trip/a.jpg",
            "Trip/a.jpg.xmp",
            "Trip/b.jpg",
            "Trip/a (2).jpg"
        ]
    );
}

#[test]
fn an_existing_file_is_never_overwritten() {
    let setup = Setup::new();
    fs::create_dir(setup.root().join("Trip")).unwrap();
    fs::write(setup.root().join("Trip/b.jpg"), "someone else's").unwrap();
    // Identical to the planned photo: it stays where it is.
    fs::write(setup.root().join("Trip/a.jpg"), "photo 0").unwrap();
    let plan = setup.plan();
    assert_eq!(plan.blocked.len(), 1);
    assert_eq!(plan.blocked[0].0, "a.jpg");

    let mut journal = setup.journal(&plan);
    // This one appears after the preview.
    fs::write(setup.root().join("Trip/b (2).jpg"), "late arrival").unwrap();
    let report = run(&RealFs, &mut journal, &progress()).unwrap();
    assert_eq!(report.problems.len(), 1);
    let after = contents(setup.root());
    assert_eq!(after["Trip/b.jpg"], "someone else's");
    assert_eq!(after["Trip/b (2).jpg"], "late arrival");
    assert_eq!(after["b.jpg"], "photo 1");

    assert!(
        RealFs
            .move_file(
                &setup.root().join("b.jpg"),
                &setup.root().join("Trip/b.jpg")
            )
            .is_err()
    );
    assert_eq!(contents(setup.root())["Trip/b.jpg"], "someone else's");
}

#[test]
fn a_file_changed_after_the_preview_is_skipped() {
    let setup = Setup::new();
    let plan = setup.plan();
    let mut journal = setup.journal(&plan);
    fs::write(setup.root().join("a.jpg"), "edited elsewhere").unwrap();
    let report = run(&RealFs, &mut journal, &progress()).unwrap();
    // The photo and its sidecar both stay.
    assert_eq!(report.problems.len(), 2);
    assert_eq!(report.done, 2);
    assert_eq!(contents(setup.root())["a.jpg"], "edited elsewhere");
    assert_eq!(contents(setup.root())["a.jpg.xmp"], "sidecar");
}

#[test]
fn undo_restores_every_path_and_removes_only_our_folders() {
    let setup = Setup::new();
    let before = contents(setup.root());
    let mut journal = setup.journal(&setup.plan());
    run(&RealFs, &mut journal, &progress()).unwrap();
    assert_eq!(organized_folders(&[setup.reload()], setup.root()), ["Trip"]);
    let report = undo(&RealFs, &mut setup.reload(), &progress()).unwrap();
    assert_eq!((report.done, report.problems.len()), (4, 0));
    assert_eq!(contents(setup.root()), before);
    assert!(!setup.root().join("Trip").exists());
    assert!(organized_folders(&[setup.reload()], setup.root()).is_empty());
}

#[test]
fn undo_leaves_changed_files_alone() {
    let setup = Setup::new();
    let mut journal = setup.journal(&setup.plan());
    run(&RealFs, &mut journal, &progress()).unwrap();
    fs::write(setup.root().join("Trip/b.jpg"), "edited after the move").unwrap();
    let report = undo(&RealFs, &mut setup.reload(), &progress()).unwrap();
    assert_eq!((report.done, report.problems.len()), (3, 1));
    assert_eq!(
        contents(setup.root())["Trip/b.jpg"],
        "edited after the move"
    );
}

#[test]
fn cancelling_leaves_a_run_that_can_be_resumed() {
    let setup = Setup::new();
    let mut journal = setup.journal(&setup.plan());
    let cancelled = progress();
    cancelled
        .cancel
        .store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(
        run(&RealFs, &mut journal, &cancelled)
            .unwrap()
            .stopped
            .is_some()
    );
    let mut journal = setup.reload();
    assert!(journal.interrupted);
    assert_eq!(resume(&RealFs, &mut journal, &progress()).unwrap().done, 4);
    assert!(!setup.reload().interrupted);
}

#[test]
fn a_journal_line_cut_short_is_ignored() {
    let setup = Setup::new();
    let journal = setup.journal(&setup.plan());
    let path = setup.data.path().join(format!("{}.jsonl", journal.id));
    let mut text = fs::read(&path).unwrap();
    text.extend(br#"{"record":"state","ind"#);
    fs::write(&path, text).unwrap();
    let mut journal = setup.reload();
    assert_eq!(resume(&RealFs, &mut journal, &progress()).unwrap().done, 4);
    assert_eq!(setup.reload().moved(), 4);
}

/// Stops the program dead just before or just after the nth move.
struct Crash {
    at: usize,
    after: bool,
    moves: Cell<usize>,
}

impl FileSystem for Crash {
    fn stat(&self, path: &Path) -> io::Result<Option<Stat>> {
        RealFs.stat(path)
    }
    fn hash(&self, path: &Path) -> io::Result<[u8; 32]> {
        RealFs.hash(path)
    }
    fn create_dir(&self, path: &Path) -> io::Result<()> {
        RealFs.create_dir(path)
    }
    fn move_file(&self, from: &Path, to: &Path) -> io::Result<()> {
        let now = self.moves.replace(self.moves.get() + 1);
        assert!(now != self.at || self.after, "simulated crash");
        RealFs.move_file(from, to)?;
        assert!(now != self.at, "simulated crash");
        Ok(())
    }
    fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        RealFs.copy_new(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        RealFs.remove_file(path)
    }
    fn free_space(&self, folder: &Path) -> io::Result<u64> {
        RealFs.free_space(folder)
    }
    fn remove_empty_dir(&self, path: &Path) -> io::Result<()> {
        RealFs.remove_empty_dir(path)
    }
}

type Action = fn(&Crash, &mut Journal, &Progress) -> io::Result<Report>;

#[test]
fn a_crash_at_any_move_can_be_resumed_or_reversed() {
    let actions: [(Action, bool); 2] = [(run, false), (undo, true)];
    for (action, undoing) in actions {
        for at in 0..4 {
            for after in [false, true] {
                for resume_it in [true, false] {
                    let setup = Setup::new();
                    let before = contents(setup.root());
                    let mut journal = setup.journal(&setup.plan());
                    if undoing {
                        run(&RealFs, &mut journal, &progress()).unwrap();
                    }
                    let crash = Crash {
                        at,
                        after,
                        moves: Cell::new(0),
                    };
                    let result = catch_unwind(AssertUnwindSafe(|| {
                        action(&crash, &mut journal, &progress())
                    }));
                    assert!(result.is_err());
                    // Each file exists exactly once.
                    assert_eq!(
                        sorted_values(&contents(setup.root())),
                        sorted_values(&before)
                    );

                    let mut journal = setup.reload();
                    assert!(journal.interrupted);
                    let report = if resume_it {
                        resume(&RealFs, &mut journal, &progress()).unwrap()
                    } else {
                        reconcile(&RealFs, &mut journal, Both::Revert).unwrap();
                        undo(&RealFs, &mut journal, &progress()).unwrap()
                    };
                    assert_eq!(report.problems, []);
                    let after_recovery = contents(setup.root());
                    assert_eq!(sorted_values(&after_recovery), sorted_values(&before));
                    // Resuming a run organizes; everything else puts files back.
                    if resume_it && !undoing {
                        assert_eq!(setup.reload().moved(), 4);
                    } else {
                        assert_eq!(after_recovery, before, "at {at}, after {after}");
                    }
                }
            }
        }
    }
}

/// Behaves as though `far` were on another drive, and can stop the program dead
/// around the nth change to the disk.
struct TwoDrives {
    far: PathBuf,
    crash_at: usize,
    when: When,
    changes: Cell<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum When {
    Before,
    /// A copy is left half written.
    During,
    After,
}

impl TwoDrives {
    fn new(far: &Path) -> Self {
        Self {
            far: far.into(),
            crash_at: usize::MAX,
            when: When::Before,
            changes: Cell::new(0),
        }
    }

    fn change(&self, half: impl FnOnce(), work: impl FnOnce() -> io::Result<()>) -> io::Result<()> {
        let now = self.changes.replace(self.changes.get() + 1);
        if now != self.crash_at {
            return work();
        }
        match self.when {
            When::Before => {}
            When::During => half(),
            When::After => work()?,
        }
        panic!("simulated crash");
    }
}

impl FileSystem for TwoDrives {
    fn stat(&self, path: &Path) -> io::Result<Option<Stat>> {
        RealFs.stat(path)
    }
    fn hash(&self, path: &Path) -> io::Result<[u8; 32]> {
        RealFs.hash(path)
    }
    fn create_dir(&self, path: &Path) -> io::Result<()> {
        RealFs.create_dir(path)
    }
    fn move_file(&self, from: &Path, to: &Path) -> io::Result<()> {
        if from.starts_with(&self.far) != to.starts_with(&self.far) {
            return Err(io::ErrorKind::CrossesDevices.into());
        }
        self.change(|| {}, || RealFs.move_file(from, to))
    }
    fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.change(
            || fs::write(to, "half").unwrap(),
            || RealFs.copy_new(from, to),
        )
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.change(|| {}, || RealFs.remove_file(path))
    }
    fn free_space(&self, folder: &Path) -> io::Result<u64> {
        RealFs.free_space(folder)
    }
    fn remove_empty_dir(&self, path: &Path) -> io::Result<()> {
        RealFs.remove_empty_dir(path)
    }
}

/// A plan from the opened folder into a separate destination.
fn plan_into(setup: &Setup, destination: &Path) -> Journal {
    let group = Selected {
        name: Some("Trip"),
        photos: setup.photos.iter().collect(),
    };
    let plan = build(
        &RealFs,
        setup.root(),
        destination,
        &[group],
        &Naming::default(),
    );
    Journal::create(
        setup.data.path(),
        setup.root(),
        Some(destination),
        &Saved::default(),
        &plan.moves,
    )
    .unwrap()
}

#[test]
fn a_chosen_destination_receives_the_folders_and_undo_brings_them_back() {
    let setup = Setup::new();
    let elsewhere = tempfile::tempdir().unwrap();
    let before = contents(setup.root());
    let mut journal = plan_into(&setup, elsewhere.path());
    assert_eq!(run(&RealFs, &mut journal, &progress()).unwrap().done, 4);
    assert!(contents(setup.root()).is_empty());
    assert_eq!(contents(elsewhere.path()).len(), 4);
    // Nothing to skip when scanning: the folders are outside.
    assert!(organized_folders(&[setup.reload()], setup.root()).is_empty());

    let report = undo(&RealFs, &mut setup.reload(), &progress()).unwrap();
    assert_eq!((report.done, report.problems.len()), (4, 0));
    assert_eq!(contents(setup.root()), before);
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);
}

#[test]
fn across_drives_every_interruption_can_be_resumed_or_reversed() {
    for undoing in [false, true] {
        for resume_it in [true, false] {
            for when in [When::Before, When::During, When::After] {
                for crash_at in 0.. {
                    let setup = Setup::new();
                    let elsewhere = tempfile::tempdir().unwrap();
                    let before = contents(setup.root());
                    let mut journal = plan_into(&setup, elsewhere.path());
                    let mut drives = TwoDrives::new(elsewhere.path());
                    if undoing {
                        run(&drives, &mut journal, &progress()).unwrap();
                        drives.changes.set(0);
                    }
                    drives.crash_at = crash_at;
                    drives.when = when;
                    let action = if undoing { undo } else { run };
                    let crashed = catch_unwind(AssertUnwindSafe(|| {
                        action(&drives, &mut journal, &progress())
                    }))
                    .is_err();
                    if !crashed {
                        // Past the last change: every point has been tried.
                        assert!(crash_at >= 12);
                        break;
                    }
                    let context =
                        format!("undoing {undoing}, resume {resume_it}, {when:?} {crash_at}");
                    // No photo is ever lost.
                    let mut present = sorted_values(&contents(setup.root()));
                    present.extend(sorted_values(&contents(elsewhere.path())));
                    for content in before.values() {
                        assert!(present.contains(content), "{context}");
                    }

                    drives.crash_at = usize::MAX;
                    let mut journal = setup.reload();
                    let report = if resume_it {
                        resume(&drives, &mut journal, &progress()).unwrap()
                    } else {
                        reconcile(&drives, &mut journal, Both::Revert).unwrap();
                        undo(&drives, &mut journal, &progress()).unwrap()
                    };
                    assert_eq!(report.problems, [], "{context}");
                    let here = contents(setup.root());
                    let there = contents(elsewhere.path());
                    if resume_it && !undoing {
                        assert!(here.is_empty(), "{context}");
                        assert_eq!(sorted_values(&there), sorted_values(&before), "{context}");
                    } else {
                        assert_eq!(here, before, "{context}");
                        assert!(there.is_empty(), "{context}");
                    }
                }
            }
        }
    }
}

/// Run with `PG_OTHER_DRIVE` set to a folder on a different drive from the
/// temporary folder.
#[test]
#[ignore = "needs a second drive"]
fn moves_to_a_real_second_drive_and_back() {
    let other = std::env::var_os("PG_OTHER_DRIVE").expect("PG_OTHER_DRIVE");
    let elsewhere = tempfile::tempdir_in(other).unwrap();
    let setup = Setup::new();
    assert!(!same_volume(setup.root(), elsewhere.path()));
    let before = contents(setup.root());
    let times = |root: &Path| fs::metadata(root).unwrap().modified().unwrap();
    let modified = times(&setup.root().join("b.jpg"));
    fs::OpenOptions::new()
        .write(true)
        .open(setup.root().join("b.jpg"))
        .unwrap()
        .set_modified(modified)
        .unwrap();

    let mut journal = plan_into(&setup, elsewhere.path());
    let report = run(&RealFs, &mut journal, &progress()).unwrap();
    assert_eq!((report.done, report.problems.len()), (4, 0));
    assert_eq!(times(&elsewhere.path().join("Trip/b.jpg")), modified);
    let report = undo(&RealFs, &mut setup.reload(), &progress()).unwrap();
    assert_eq!((report.done, report.problems.len()), (4, 0));
    assert_eq!(contents(setup.root()), before);
    assert_eq!(times(&setup.root().join("b.jpg")), modified);
}
