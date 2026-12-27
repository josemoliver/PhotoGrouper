//! Deleting photos the user selected: to the Recycle Bin, or for good. Nothing
//! here runs except on a plan the user has seen and confirmed.

use std::{
    collections::{BTreeSet, HashSet},
    fs::OpenOptions,
    io::{self, Write},
    path::Path,
    sync::atomic::Ordering::Relaxed,
    time::SystemTime,
};

use photogrouper_core::model::{Photo, PhotoId};

use crate::{fsops::FileSystem, library::Progress, plan::resolve};

#[derive(Debug, Clone, PartialEq)]
pub struct DeleteFile {
    /// Relative to the opened folder.
    pub path: String,
    pub size: u64,
    pub modified: u64,
    /// The photo or video this file is, or belongs to.
    pub photo: PhotoId,
}

#[derive(Debug, Default)]
pub struct DeletePlan {
    /// Each photo's own file comes before the files that belong to it.
    pub files: Vec<DeleteFile>,
    pub blocked: Vec<(String, String)>,
    /// Companions left because a photo that stays shares their name.
    pub kept: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Deleted {
    pub files: usize,
    /// Photos whose own file is gone.
    pub photos: BTreeSet<PhotoId>,
    pub problems: Vec<(String, String)>,
    pub stopped: Option<String>,
}

/// Folder and name without extension, as companion pairing sees them.
fn stem(path: &str) -> String {
    let lower = path.to_lowercase();
    lower
        .rsplit_once('.')
        .map_or(lower.clone(), |(stem, _)| stem.to_string())
}

/// `photos` must be indexed by ID, and `chosen` must be valid IDs.
pub fn plan(
    fs: &impl FileSystem,
    root: &Path,
    photos: &[Photo],
    chosen: &BTreeSet<PhotoId>,
) -> DeletePlan {
    let staying: HashSet<String> = photos
        .iter()
        .filter(|p| !chosen.contains(&p.id))
        .map(|p| stem(&p.relative_path))
        .collect();
    let mut plan = DeletePlan::default();
    for &id in chosen {
        let photo = &photos[id as usize];
        let mut paths = vec![&photo.relative_path];
        if staying.contains(&stem(&photo.relative_path)) {
            plan.kept.extend(photo.companions.iter().cloned());
        } else {
            paths.extend(&photo.companions);
        }
        let checked: Result<Vec<_>, (String, String)> = paths
            .into_iter()
            .map(|path| {
                let refuse = |why: &str| (path.clone(), why.to_string());
                match fs.stat(&resolve(root, path)) {
                    Ok(Some(s)) if s.is_dir || s.is_link => Err(refuse("not an ordinary file")),
                    Ok(Some(s)) if s.online_only => Err(refuse(
                        "online only: delete it through your sync service instead",
                    )),
                    Ok(Some(s)) => Ok(DeleteFile {
                        path: path.clone(),
                        size: s.size,
                        modified: s.modified,
                        photo: id,
                    }),
                    Ok(None) => Err(refuse("no longer there")),
                    Err(e) => Err((path.clone(), e.to_string())),
                }
            })
            .collect();
        // A photo and its companions go together or not at all.
        match checked {
            Ok(files) => plan.files.extend(files),
            Err(reason) => plan.blocked.push(reason),
        }
    }
    plan
}

/// Records each file before deleting it, since this cannot be undone here.
fn record(log: &Path, path: &Path, size: u64, permanent: bool) -> io::Result<()> {
    if let Some(parent) = log.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let time = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut line = serde_json::json!({
        "time": time,
        "path": path.to_string_lossy(),
        "size": size,
        "how": if permanent { "permanent" } else { "recycleBin" },
    })
    .to_string();
    line.push('\n');
    let mut file = OpenOptions::new().create(true).append(true).open(log)?;
    file.write_all(line.as_bytes())?;
    file.sync_data()
}

pub fn run(
    fs: &impl FileSystem,
    root: &Path,
    plan: &DeletePlan,
    permanent: bool,
    log: &Path,
    progress: &Progress,
) -> Deleted {
    let mut result = Deleted::default();
    let mut failed = HashSet::new();
    progress.total.store(plan.files.len(), Relaxed);
    let mut current = None;
    for (done, file) in plan.files.iter().enumerate() {
        progress.done.store(done, Relaxed);
        // Stop only between photos, never between a photo and its companions.
        if current != Some(file.photo) && progress.cancel.load(Relaxed) {
            result.stopped = Some("Cancelled.".into());
            break;
        }
        current = Some(file.photo);
        if failed.contains(&file.photo) {
            continue;
        }
        let path = resolve(root, &file.path);
        let mut problem = |why: String| {
            result.problems.push((file.path.clone(), why));
        };
        match fs.stat(&path) {
            Ok(Some(s))
                if !s.is_dir
                    && !s.is_link
                    && !s.online_only
                    && s.size == file.size
                    && s.modified == file.modified => {}
            Ok(Some(_)) => {
                problem("changed since you confirmed, so it was left alone".into());
                failed.insert(file.photo);
                continue;
            }
            Ok(None) => {
                problem("no longer there".into());
                failed.insert(file.photo);
                continue;
            }
            Err(e) => {
                problem(e.to_string());
                failed.insert(file.photo);
                continue;
            }
        }
        if let Err(e) = record(log, &path, file.size, permanent) {
            result.stopped = Some(format!("Stopped: the deletion could not be recorded ({e})"));
            break;
        }
        let deleted = if permanent {
            fs.remove_file(&path)
        } else {
            fs.recycle(&path)
        };
        if let Err(e) = deleted {
            problem(e.to_string());
            // It may be gone all the same, and then must leave the list.
            // Only a file seen to be missing from a folder that is there.
            let gone = matches!(fs.stat(&path), Ok(None)) && matches!(fs.stat(root), Ok(Some(_)));
            if !gone {
                failed.insert(file.photo);
                continue;
            }
        } else {
            result.files += 1;
        }
        // The first file of a photo is the photo itself.
        result.photos.insert(file.photo);
    }
    progress.done.store(plan.files.len(), Relaxed);
    result
}
