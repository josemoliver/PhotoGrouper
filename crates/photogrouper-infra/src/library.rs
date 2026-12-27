//! Turns a folder into photos the clustering engine understands.

use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::Path,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    thread,
};

use jiff::{Timestamp, tz::TimeZone};
use nom_exif::MediaParser;
use photogrouper_core::{
    classify::{Clues, classify},
    companion::pair,
    model::{Photo, SourceKind, TimeSource},
    time::{TimeInputs, resolve, utc_with_offset},
};
use tzf_rs::DefaultFinder;

use crate::{
    metadata::{RawMetadata, read},
    scan::{FileEntry, ScanOptions, scan},
};

const READERS: usize = 4;

#[derive(Debug, Default)]
pub struct Library {
    pub photos: Vec<Photo>,
    /// Files left alone: videos, unsupported formats, and so on.
    pub ignored: Vec<String>,
    /// Photos or folders that could not be read.
    pub errors: Vec<(String, String)>,
}

/// Shared with the caller while a folder is being read.
#[derive(Debug, Default)]
pub struct Progress {
    pub total: AtomicUsize,
    pub done: AtomicUsize,
    pub cancel: AtomicBool,
}

/// Never opens an online-only file.
pub fn load(root: &Path, options: &ScanOptions) -> io::Result<Library> {
    load_with(root, options, &Progress::default())
}

/// Returns `ErrorKind::Interrupted` if cancelled.
pub fn load_with(root: &Path, options: &ScanOptions, progress: &Progress) -> io::Result<Library> {
    let scanned = scan(root, options)?;
    let paths: Vec<String> = scanned
        .files
        .iter()
        .map(|f| f.relative_path.clone())
        .collect();
    let pairing = pair(&paths);
    let by_path: HashMap<&str, &FileEntry> = scanned
        .files
        .iter()
        .map(|f| (f.relative_path.as_str(), f))
        .collect();
    let entries: Vec<(&FileEntry, Vec<String>)> = pairing
        .photos
        .into_iter()
        .filter_map(|(path, companions)| Some((*by_path.get(path.as_str())?, companions)))
        .collect();

    progress.total.store(entries.len(), Relaxed);
    let metadata = read_all(root, &entries, progress);
    if progress.cancel.load(Relaxed) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let finder = DefaultFinder::new();
    let root_name = root.file_name().unwrap_or_default().to_string_lossy();
    let now = Timestamp::now();
    let mut library = Library {
        photos: Vec::new(),
        ignored: pairing.ignored,
        errors: scanned.errors,
    };

    for (id, ((entry, companions), read)) in (0u32..).zip(entries.into_iter().zip(metadata)) {
        let raw = read.unwrap_or_else(|error| {
            library.errors.push((entry.relative_path.clone(), error));
            RawMetadata::default()
        });
        let name = entry.relative_path.rsplit('/').next().unwrap_or_default();
        let location_zone = raw
            .location
            .and_then(|p| TimeZone::get(finder.get_tz_name(p.lon, p.lat)).ok());
        // A UTC instant is shown in the time of the place it was recorded.
        let zoned = raw.video_utc.map(|utc| {
            let zone = location_zone.clone().unwrap_or_else(TimeZone::system);
            let zoned = utc.to_zoned_datetime(zone);
            (zoned.datetime(), zoned.offset().seconds())
        });
        let mut time = resolve(&TimeInputs {
            exif_local: raw.local.or(zoned.map(|z| z.0)),
            exif_offset_seconds: raw.offset_seconds.or(zoned.map(|z| z.1)),
            gps_utc: raw.gps_utc,
            file_name: name,
            modified: entry.modified,
            created: entry.created,
            location_zone,
            default_zone: TimeZone::system(),
            now,
        });
        if zoned.is_some()
            && raw.location.is_none()
            && let Some(time) = time.as_mut()
        {
            time.offset_assumed = true;
        }
        // An online-only file was not read, so nothing says it is not a photo.
        let kind = if entry.online_only {
            SourceKind::Unknown
        } else {
            let untagged = raw.local.is_none()
                && zoned.is_none()
                && raw.gps_utc.is_none()
                && raw.location.is_none();
            classify(&Clues {
                path: &entry.relative_path,
                root_name: &root_name,
                has_camera: raw.device.is_some(),
                dimensions: raw.dimensions,
                untagged,
                marked: raw.marked_screenshot,
            })
        };
        library.photos.push(Photo {
            id,
            relative_path: entry.relative_path.clone(),
            size_bytes: entry.size_bytes,
            kind,
            time,
            location: raw.location,
            device: raw.device,
            companions,
            online_only: entry.online_only,
        });
    }
    borrow_offsets(&mut library.photos);
    Ok(library)
}

fn read_all(
    root: &Path,
    entries: &[(&FileEntry, Vec<String>)],
    progress: &Progress,
) -> Vec<Result<RawMetadata, String>> {
    let chunk = entries.len().div_ceil(READERS).max(1);
    thread::scope(|scope| {
        let workers: Vec<_> = entries
            .chunks(chunk)
            .map(|part| {
                scope.spawn(move || {
                    let mut parser = MediaParser::new();
                    part.iter()
                        .map(|(entry, _)| {
                            progress.done.fetch_add(1, Relaxed);
                            if entry.online_only || progress.cancel.load(Relaxed) {
                                Ok(RawMetadata::default())
                            } else {
                                read(&mut parser, &root.join(&entry.relative_path))
                            }
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("per-file panics are caught in `read`"))
            .collect()
    })
}

/// Rule 3 of section 7.3: a photo with no offset takes the one from the
/// nearest-in-time photo of the same device.
fn borrow_offsets(photos: &mut [Photo]) {
    let offset = |p: &Photo| {
        let t = p.time.filter(|t| !t.offset_assumed)?;
        let as_utc = utc_with_offset(t.local, 0)?;
        Some((
            p.device.clone()?,
            t.utc,
            (as_utc.as_second() - t.utc.as_second()) as i32,
        ))
    };
    let mut known: HashMap<String, BTreeMap<Timestamp, i32>> = HashMap::new();
    for (device, utc, seconds) in photos.iter().filter_map(offset) {
        known.entry(device).or_default().insert(utc, seconds);
    }
    for photo in photos {
        let (Some(time), Some(device)) = (photo.time.as_mut(), photo.device.as_ref()) else {
            continue;
        };
        if !time.offset_assumed || time.source != TimeSource::ExifLocal {
            continue;
        }
        let Some(offsets) = known.get(device) else {
            continue;
        };
        let before = offsets.range(..=time.utc).next_back();
        let after = offsets.range(time.utc..).next();
        let nearest = before
            .into_iter()
            .chain(after)
            .min_by_key(|(utc, _)| (utc.as_second() - time.utc.as_second()).abs());
        if let Some(utc) = nearest.and_then(|(_, seconds)| utc_with_offset(time.local, *seconds)) {
            time.utc = utc;
        }
    }
}
