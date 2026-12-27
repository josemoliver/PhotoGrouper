mod common;

use std::{fs, sync::atomic::Ordering::Relaxed};

use common::{Exif, write_jpeg};
use photogrouper_infra::{
    duplicates::find, fsops::RealFs, library::Progress, library::load, scan::ScanOptions,
};

#[test]
fn finds_identical_files_and_keeps_the_fullest_plainest_copy() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("backup")).unwrap();
    for name in ["a.jpg", "a (1).jpg", "backup/a.jpg"] {
        fs::write(root.join(name), b"same bytes").unwrap();
    }
    // The same size, different content.
    fs::write(root.join("b.jpg"), b"other data").unwrap();
    fs::write(root.join("backup/a.aae"), b"edits").unwrap();
    write_jpeg(&root.join("alone.jpg"), &Exif::default());
    fs::write(root.join("empty1.jpg"), b"").unwrap();
    fs::write(root.join("empty2.jpg"), b"").unwrap();

    let photos = load(root, &ScanOptions::default()).unwrap().photos;
    let found = find(&RealFs, root, &photos, &Progress::default()).unwrap();
    let names: Vec<Vec<&str>> = found
        .sets
        .iter()
        .map(|set| {
            set.iter()
                .map(|&id| photos[id as usize].relative_path.as_str())
                .collect()
        })
        .collect();
    assert_eq!(names, [["backup/a.jpg", "a.jpg", "a (1).jpg"]]);
    assert!(found.unchecked.is_empty());

    fs::remove_file(root.join("a.jpg")).unwrap();
    let found = find(&RealFs, root, &photos, &Progress::default()).unwrap();
    assert_eq!(found.sets[0].len(), 2);
    assert_eq!(
        found.unchecked,
        [("a.jpg".into(), "no longer there".into())]
    );

    let cancelled = Progress::default();
    cancelled.cancel.store(true, Relaxed);
    assert!(find(&RealFs, root, &photos, &cancelled).is_err());
}
