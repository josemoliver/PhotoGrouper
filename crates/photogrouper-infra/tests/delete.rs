use std::{collections::BTreeSet, fs, path::Path};

use photogrouper_infra::{
    delete::{plan, run},
    fsops::RealFs,
    library::{Library, Progress, load},
};

fn folder() -> (tempfile::TempDir, Library) {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "a.jpg", "a.mov", "a.aae", "b.jpg", "c.jpg", "c.heic", "c.mov",
    ] {
        fs::write(dir.path().join(name), name).unwrap();
    }
    let library = load(dir.path(), &Default::default()).unwrap();
    (dir, library)
}

fn id(library: &Library, name: &str) -> u32 {
    library
        .photos
        .iter()
        .find(|p| p.relative_path == name)
        .unwrap()
        .id
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn permanent_delete_takes_companions_and_records_each_file() {
    let (dir, library) = folder();
    let chosen = BTreeSet::from([id(&library, "a.jpg")]);
    let plan = plan(&RealFs, dir.path(), &library.photos, &chosen);
    let paths: Vec<_> = plan.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths[0], "a.jpg");
    assert_eq!(plan.files.len(), 3);

    let logs = tempfile::tempdir().unwrap();
    let log = logs.path().join("deletions.log");
    let done = run(&RealFs, dir.path(), &plan, true, &log, &Progress::default());
    assert_eq!(done.files, 3);
    assert_eq!(done.photos, chosen);
    assert!(done.problems.is_empty(), "{:?}", done.problems);
    assert_eq!(names(dir.path()), ["b.jpg", "c.heic", "c.jpg", "c.mov"]);
    assert_eq!(fs::read_to_string(log).unwrap().lines().count(), 3);
}

#[test]
fn a_companion_shared_with_a_photo_that_stays_is_kept() {
    let (dir, library) = folder();
    let chosen = BTreeSet::from([id(&library, "c.jpg")]);
    let plan = plan(&RealFs, dir.path(), &library.photos, &chosen);
    assert_eq!(plan.files.len(), 1);
    assert_eq!(plan.kept, ["c.mov"]);
}

#[test]
fn a_file_changed_after_the_preview_is_left_alone_with_its_companions() {
    let (dir, library) = folder();
    let chosen = BTreeSet::from([id(&library, "a.jpg"), id(&library, "b.jpg")]);
    let plan = plan(&RealFs, dir.path(), &library.photos, &chosen);
    fs::write(dir.path().join("a.jpg"), "edited since").unwrap();
    let log = dir.path().join("log/deletions.log");
    let done = run(&RealFs, dir.path(), &plan, true, &log, &Progress::default());
    assert_eq!(done.photos, BTreeSet::from([id(&library, "b.jpg")]));
    assert_eq!(done.problems.len(), 1);
    assert!(dir.path().join("a.mov").exists() && dir.path().join("a.aae").exists());
}

/// Leaves two small files in the Recycle Bin, so it only runs when asked.
#[test]
#[ignore = "uses the real Recycle Bin"]
fn recycling_moves_files_to_the_bin() {
    let (dir, library) = folder();
    let chosen = BTreeSet::from([id(&library, "b.jpg"), id(&library, "c.heic")]);
    let plan = plan(&RealFs, dir.path(), &library.photos, &chosen);
    let log = dir.path().join("log/deletions.log");
    let done = run(
        &RealFs,
        dir.path(),
        &plan,
        false,
        &log,
        &Progress::default(),
    );
    assert!(done.problems.is_empty(), "{:?}", done.problems);
    assert_eq!(done.photos, chosen);
    assert!(!dir.path().join("b.jpg").exists());
}

/// Set `PG_NO_BIN` to a folder on a drive without a Recycle Bin.
#[test]
#[ignore = "needs a drive without a Recycle Bin"]
fn without_a_bin_nothing_is_erased() {
    let base = std::env::var_os("PG_NO_BIN").expect("PG_NO_BIN");
    let dir = tempfile::tempdir_in(base).unwrap();
    let file = dir.path().join("keep.jpg");
    fs::write(&file, "keep").unwrap();
    let error = photogrouper_infra::recycle::recycle(&file).unwrap_err();
    assert!(file.exists(), "{error}");
    println!("{error}");
}
