//! Finding photos and videos whose files are byte-for-byte the same. This only
//! reads; removing a copy is `delete`'s job, after the user has chosen it.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
    io,
    path::Path,
    sync::atomic::Ordering::Relaxed,
};

use photogrouper_core::model::{Photo, PhotoId};

use crate::{fsops::FileSystem, library::Progress, plan::resolve};

#[derive(Debug, Default, PartialEq)]
pub struct Duplicates {
    /// Each set has two or more identical files, the one to keep first.
    pub sets: Vec<Vec<PhotoId>>,
    /// Files that might be copies but could not be compared.
    pub unchecked: Vec<(String, String)>,
}

/// Only files of equal size are read, and online-only files never are.
/// Returns `ErrorKind::Interrupted` if cancelled.
pub fn find(
    fs: &impl FileSystem,
    root: &Path,
    photos: &[Photo],
    progress: &Progress,
) -> io::Result<Duplicates> {
    let mut by_size: BTreeMap<u64, Vec<&Photo>> = BTreeMap::new();
    for photo in photos.iter().filter(|p| p.size_bytes > 0) {
        by_size.entry(photo.size_bytes).or_default().push(photo);
    }
    by_size.retain(|_, same| same.len() > 1);
    progress
        .total
        .store(by_size.values().map(Vec::len).sum(), Relaxed);

    let mut found = Duplicates::default();
    let mut done = 0;
    for (size, same) in by_size {
        let mut by_hash: HashMap<[u8; 32], Vec<&Photo>> = HashMap::new();
        for photo in same {
            if progress.cancel.load(Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            progress.done.store(done, Relaxed);
            done += 1;
            let path = resolve(root, &photo.relative_path);
            let why = match fs.stat(&path) {
                Ok(Some(s)) if s.online_only => "online only, so it was not downloaded".into(),
                Ok(Some(s)) if s.is_dir || s.is_link => "not an ordinary file".into(),
                Ok(Some(s)) if s.size != size => "changed since the folder was read".into(),
                Ok(Some(_)) => match fs.hash(&path) {
                    Ok(hash) => {
                        by_hash.entry(hash).or_default().push(photo);
                        continue;
                    }
                    Err(e) => e.to_string(),
                },
                Ok(None) => "no longer there".into(),
                Err(e) => e.to_string(),
            };
            found.unchecked.push((photo.relative_path.clone(), why));
        }
        for mut copies in by_hash.into_values().filter(|c| c.len() > 1) {
            // Keep the copy with the most files belonging to it, then the
            // plainest path: "IMG_1.jpg" before "IMG_1 (1).jpg".
            copies.sort_by_key(|p| {
                (
                    Reverse(p.companions.len()),
                    p.relative_path.len(),
                    &p.relative_path,
                )
            });
            found.sets.push(copies.iter().map(|p| p.id).collect());
        }
    }
    found.sets.sort();
    progress.done.store(done, Relaxed);
    Ok(found)
}
