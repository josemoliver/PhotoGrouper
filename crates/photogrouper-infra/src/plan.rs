//! Works out exactly which files would move where (spec sections 10.1 to 10.3).
//! Building a plan changes nothing.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use photogrouper_core::{
    model::Photo,
    naming::{Naming, date_span, folder_path},
};
use serde::{Deserialize, Serialize};

use crate::fsops::{FileSystem, Stat, same_volume};

const MAX_SUFFIX: u32 = 999;
/// Left free on the destination drive after copying.
const SPARE_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileMove {
    /// `/`-separated, relative to the opened folder.
    pub from: String,
    /// Relative to the destination folder.
    pub to: String,
    pub size: u64,
    pub modified: u64,
    /// A photo and its companions share a number; the photo comes first.
    pub set: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    pub path: String,
    pub existing: bool,
    pub photos: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    pub moves: Vec<FileMove>,
    pub folders: Vec<Folder>,
    /// Files that stay where they are, and why.
    pub blocked: Vec<(String, String)>,
    /// Old and new file names that differ.
    pub renamed: Vec<(String, String)>,
    pub warnings: Vec<String>,
    /// Why nothing at all can be moved.
    pub problem: Option<String>,
    /// Bytes to be copied, when the destination is on another drive.
    pub copy_bytes: Option<u64>,
}

/// One group the user marked ready.
pub struct Selected<'a> {
    pub name: Option<&'a str>,
    /// Excluded photos already removed.
    pub photos: Vec<&'a Photo>,
}

pub fn resolve(root: &Path, relative: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    path.extend(relative.split('/').filter(|part| !part.is_empty()));
    path
}

fn split_name(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// `IMG_1.jpg.xmp` with stem `IMG_1` becomes `IMG_1 (2).jpg.xmp`.
fn suffixed(name: &str, photo_stem: &str, number: u32) -> String {
    if number < 2 {
        return name.to_string();
    }
    let shared = name
        .get(..photo_stem.len())
        .is_some_and(|start| start.to_lowercase() == photo_stem.to_lowercase());
    let at = if shared {
        photo_stem.len()
    } else {
        stem(name).len()
    };
    format!("{} ({number}){}", &name[..at], &name[at..])
}

/// Why `destination` cannot hold organized photos. `forbidden` lists folders,
/// such as Windows itself, that nothing may be moved into.
pub fn destination_problem(
    fs: &impl FileSystem,
    destination: &Path,
    forbidden: &[PathBuf],
) -> Option<String> {
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let wanted = lower(destination);
    if forbidden.iter().any(|f| wanted.starts_with(lower(f))) {
        return Some("That folder belongs to Windows or an application".into());
    }
    match fs.stat(destination) {
        // A link chosen by the user is followed; they picked it.
        Ok(Some(s)) if s.is_dir || s.is_link => None,
        Ok(_) => Some("The destination folder is not available. Is its drive connected?".into()),
        Err(e) => Some(format!("The destination folder cannot be read: {e}")),
    }
}

/// Every existing part of the folder must be a real folder, so that a junction
/// cannot lead the move somewhere else.
fn check_folder(fs: &impl FileSystem, root: &Path, folder: &str) -> Result<bool, String> {
    let mut path = root.to_path_buf();
    for part in folder.split('/') {
        path.push(part);
        match fs.stat(&path) {
            Ok(None) => return Ok(false),
            Ok(Some(s)) if s.is_dir && !s.is_link => {}
            Ok(Some(_)) => return Err(format!("\"{part}\" is a file or a link, not a folder")),
            Err(e) => return Err(format!("\"{part}\" cannot be checked: {e}")),
        }
    }
    Ok(true)
}

/// `destination` is the folder to create the group folders in; pass `root` for
/// the opened folder itself.
pub fn build(
    fs: &impl FileSystem,
    root: &Path,
    destination: &Path,
    groups: &[Selected],
    naming: &Naming,
) -> Plan {
    let mut plan = Plan::default();
    let mut used_folders = HashSet::new();
    let mut claimed = HashSet::new();
    let mut set = 0;

    for group in groups {
        if group.photos.is_empty() {
            continue;
        }
        let span = date_span(group.photos.iter().copied(), naming);
        let wanted = folder_path(group.name, span, naming);
        let mut folder = wanted.clone();
        for number in 2.. {
            if used_folders.insert(folder.to_lowercase()) {
                break;
            }
            folder = format!("{wanted} ({number})");
        }
        if span.is_none() && naming.date_prefix {
            plan.warnings.push(format!(
                "\"{folder}\" has no reliable date, so no date prefix"
            ));
        }
        let existing = match check_folder(fs, destination, &folder) {
            Ok(existing) => existing,
            Err(reason) => {
                let blocked = group
                    .photos
                    .iter()
                    .map(|p| (p.relative_path.clone(), reason.clone()));
                plan.blocked.extend(blocked);
                continue;
            }
        };

        let mut count = 0;
        for photo in &group.photos {
            let (parent, _) = split_name(&photo.relative_path);
            let here = resolve(root, parent).to_string_lossy().to_lowercase();
            let there = resolve(destination, &folder)
                .to_string_lossy()
                .to_lowercase();
            if here == there {
                continue;
            }
            match place(fs, root, destination, photo, &folder, &mut claimed) {
                Ok(files) => {
                    set += 1;
                    count += 1;
                    for (from, to, stat) in files {
                        if split_name(&from).1 != split_name(&to).1 {
                            plan.renamed
                                .push((from.clone(), split_name(&to).1.to_string()));
                        }
                        plan.moves.push(FileMove {
                            from,
                            to,
                            size: stat.size,
                            modified: stat.modified,
                            set,
                        });
                    }
                }
                Err(reason) => plan.blocked.push((photo.relative_path.clone(), reason)),
            }
        }
        if count > 0 {
            plan.folders.push(Folder {
                path: folder,
                existing,
                photos: count,
            });
        }
    }
    if !same_volume(root, destination) {
        let bytes = plan.moves.iter().map(|m| m.size).sum();
        plan.copy_bytes = Some(bytes);
        match fs.free_space(destination) {
            Ok(free) if free >= bytes + SPARE_BYTES => {}
            Ok(free) => {
                plan.problem = Some(format!(
                    "Not enough space on that drive: {} MB needed, {} MB free",
                    (bytes + SPARE_BYTES) >> 20,
                    free >> 20
                ));
            }
            Err(e) => plan.problem = Some(format!("Cannot check free space: {e}")),
        }
    }
    plan
}

/// Chooses target names for a photo and its companions.
fn place(
    fs: &impl FileSystem,
    root: &Path,
    destination: &Path,
    photo: &Photo,
    folder: &str,
    claimed: &mut HashSet<String>,
) -> Result<Vec<(String, String, Stat)>, String> {
    let online = "Online only; download it first";
    if photo.online_only {
        return Err(online.into());
    }
    let mut files = Vec::new();
    for (index, from) in std::iter::once(&photo.relative_path)
        .chain(&photo.companions)
        .enumerate()
    {
        match fs.stat(&resolve(root, from)) {
            Ok(Some(s)) if s.online_only => return Err(online.into()),
            Ok(Some(s)) if index > 0 || s.size == photo.size_bytes => files.push((from, s)),
            // A companion that has gone is simply not moved.
            Ok(None) if index > 0 => {}
            Ok(_) => return Err("Changed or removed since the folder was read".into()),
            Err(e) => return Err(format!("Cannot be checked: {e}")),
        }
    }

    let (_, photo_name) = split_name(&photo.relative_path);
    for number in 1..=MAX_SUFFIX {
        let targets: Vec<String> = files
            .iter()
            .map(|(from, _)| {
                let name = suffixed(split_name(from).1, stem(photo_name), number);
                format!("{folder}/{name}")
            })
            .collect();
        let mut free = true;
        for (index, (target, (from, stat))) in targets.iter().zip(&files).enumerate() {
            if claimed.contains(&target.to_lowercase()) {
                free = false;
                continue;
            }
            let there = fs
                .stat(&resolve(destination, target))
                .map_err(|e| format!("Cannot check the destination: {e}"))?;
            let Some(there) = there else { continue };
            free = false;
            let same = index == 0
                && !there.is_dir
                && !there.online_only
                && there.size == stat.size
                && matches!(
                    (
                        fs.hash(&resolve(root, from)),
                        fs.hash(&resolve(destination, target))
                    ),
                    (Ok(a), Ok(b)) if a == b
                );
            if same {
                return Err("An identical copy is already in the destination".into());
            }
        }
        if free {
            claimed.extend(targets.iter().map(|t| t.to_lowercase()));
            return Ok(files
                .into_iter()
                .zip(targets)
                .map(|((from, stat), to)| (from.clone(), to, stat))
                .collect());
        }
    }
    Err("Too many files already have this name".into())
}
