mod common;

use std::{collections::BTreeMap, fs, path::Path, time::SystemTime};

use common::{Exif, write_jpeg, write_mp4};
use photogrouper_core::model::{SourceKind, TimeSource};
use photogrouper_infra::{library::load, scan::ScanOptions};

fn snapshot(dir: &Path, out: &mut BTreeMap<String, (Vec<u8>, SystemTime)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            snapshot(&path, out);
        } else {
            let modified = fs::metadata(&path).unwrap().modified().unwrap();
            out.insert(
                path.display().to_string(),
                (fs::read(&path).unwrap(), modified),
            );
        }
    }
}

#[test]
fn reads_exif_accounts_for_every_file_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_jpeg(
        &root.join("trip/IMG_0001.jpg"),
        &Exif {
            model: Some("Pixel 9"),
            taken: Some("2025:06:13 17:00:00"),
            offset: Some("-04:00"),
            north_west: Some(((18, 24), (66, 3))),
        },
    );
    write_jpeg(
        &root.join("IMG_0002.jpg"),
        &Exif {
            taken: Some("2025:06:14 09:30:00"),
            ..Default::default()
        },
    );
    // Beside a photo of the same name, so part of it.
    fs::write(root.join("trip/IMG_0001.mov"), b"live photo").unwrap();
    fs::write(root.join("trip/IMG_0001.aae"), b"sidecar").unwrap();
    fs::write(root.join("broken.jpg"), b"not a picture").unwrap();
    fs::write(root.join("notes.txt"), b"hello").unwrap();
    write_jpeg(&root.join("skip/IMG_0003.jpg"), &Exif::default());

    let mut before = BTreeMap::new();
    snapshot(root, &mut before);
    let options = ScanOptions {
        excluded: vec!["Skip".into()],
        ..Default::default()
    };
    let library = load(root, &options).unwrap();
    let mut after = BTreeMap::new();
    snapshot(root, &mut after);
    assert_eq!(before, after);

    let paths: Vec<_> = library
        .photos
        .iter()
        .map(|p| p.relative_path.as_str())
        .collect();
    assert_eq!(paths, ["IMG_0002.jpg", "broken.jpg", "trip/IMG_0001.jpg"]);
    assert_eq!(library.ignored, ["notes.txt"]);
    assert_eq!(library.errors.len(), 1, "{:?}", library.errors);
    assert_eq!(library.errors[0].0, "broken.jpg");

    let full = &library.photos[2];
    let time = full.time.unwrap();
    assert_eq!(time.source, TimeSource::ExifWithOffset);
    assert_eq!(time.utc.to_string(), "2025-06-13T21:00:00Z");
    assert_eq!(full.device.as_deref(), Some("Pixel 9"));
    assert_eq!(full.kind, SourceKind::Camera);
    let location = full.location.unwrap();
    assert!((location.lat - 18.4).abs() < 1e-6 && (location.lon + 66.05).abs() < 1e-6);
    assert_eq!(full.companions, ["trip/IMG_0001.aae", "trip/IMG_0001.mov"]);

    assert_eq!(
        library.photos[0].time.unwrap().source,
        TimeSource::ExifLocal
    );
}

#[test]
fn subfolders_can_be_left_out() {
    let dir = tempfile::tempdir().unwrap();
    write_jpeg(&dir.path().join("a.jpg"), &Exif::default());
    write_jpeg(&dir.path().join("sub/b.jpg"), &Exif::default());
    let options = ScanOptions {
        include_subfolders: false,
        ..Default::default()
    };
    assert_eq!(load(dir.path(), &options).unwrap().photos.len(), 1);
}

#[test]
fn a_video_on_its_own_is_dated_and_placed() {
    let dir = tempfile::tempdir().unwrap();
    // 2025-06-13 21:00:00 UTC, recorded in Puerto Rico.
    write_mp4(
        &dir.path().join("clip.mp4"),
        1_749_848_400,
        "+18.4000-066.0500/",
    );
    let library = load(dir.path(), &ScanOptions::default()).unwrap();
    assert!(library.errors.is_empty(), "{:?}", library.errors);
    let video = &library.photos[0];
    let time = video.time.unwrap();
    assert_eq!(time.utc.to_string(), "2025-06-13T21:00:00Z");
    // Shown in the time of the place, not the computer's.
    assert_eq!(time.local.to_string(), "2025-06-13T17:00:00");
    assert!(time.source.is_reliable() && !time.offset_assumed);
    let location = video.location.unwrap();
    assert!((location.lat - 18.4).abs() < 1e-4 && (location.lon + 66.05).abs() < 1e-4);
    assert_eq!(video.kind, SourceKind::Unknown);
}

/// A camera-sized PNG whose only clue is an EXIF user comment, as iOS writes it.
fn png_with_comment(comment: &str) -> Vec<u8> {
    let text = [b"ASCII\0\0\0", comment.as_bytes()].concat();
    let mut tiff = b"II*\0\x08\0\0\0".to_vec();
    // IFD0 points to the EXIF directory at 26, whose one value is at 44.
    for (tag, kind, count, value) in [
        (0x8769u16, 4u16, 1u32, 26u32),
        (0x9286, 7, text.len() as u32, 44),
    ] {
        tiff.extend(1u16.to_le_bytes());
        tiff.extend(tag.to_le_bytes());
        tiff.extend(kind.to_le_bytes());
        tiff.extend(count.to_le_bytes());
        tiff.extend(value.to_le_bytes());
        tiff.extend(0u32.to_le_bytes());
    }
    tiff.extend(text);

    let size = [4032u32.to_be_bytes(), 3024u32.to_be_bytes()].concat();
    let header = [size.as_slice(), &[8, 2, 0, 0, 0]].concat();
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, body) in [(b"IHDR", header), (b"eXIf", tiff), (b"IEND", Vec::new())] {
        png.extend((body.len() as u32).to_be_bytes());
        png.extend(name);
        png.extend(body);
        // The checksum is not verified by the reader.
        png.extend([0; 4]);
    }
    png
}

#[test]
fn a_screenshot_comment_is_read_from_exif() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("IMG_1.png"), png_with_comment("Screenshot")).unwrap();
    fs::write(dir.path().join("IMG_2.png"), png_with_comment("Holiday")).unwrap();
    let library = load(dir.path(), &ScanOptions::default()).unwrap();
    assert!(library.errors.is_empty(), "{:?}", library.errors);
    let kinds: Vec<_> = library.photos.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, [SourceKind::Screenshot, SourceKind::Unknown]);
}
