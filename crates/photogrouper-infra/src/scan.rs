//! Lists files without opening them (FR-SCAN-02, 05, 06).

use std::{fs, io, path::Path};

use jiff::Timestamp;
use walkdir::{DirEntry, WalkDir};

const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;
const OFFLINE: u32 = 0x1000;
const RECALL_ON_OPEN: u32 = 0x4_0000;
const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;

#[derive(Debug, Clone)]
pub struct FileEntry {
    /// `/`-separated, relative to the scanned folder.
    pub relative_path: String,
    pub size_bytes: u64,
    pub modified: Option<Timestamp>,
    pub created: Option<Timestamp>,
    /// Reading the content would download it.
    pub online_only: bool,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub files: Vec<FileEntry>,
    pub errors: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub include_subfolders: bool,
    /// `/`-separated folders relative to the root.
    pub excluded: Vec<String>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            include_subfolders: true,
            excluded: Vec::new(),
        }
    }
}

pub fn scan(root: &Path, options: &ScanOptions) -> io::Result<Scan> {
    if !fs::metadata(root)?.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotADirectory, "not a folder"));
    }
    let mut result = Scan::default();
    // Junctions and directory symlinks are never followed. Cloud placeholder
    // folders are not links, so they are still entered.
    let walker = WalkDir::new(root)
        .follow_links(false)
        .max_depth(if options.include_subfolders {
            usize::MAX
        } else {
            1
        })
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !skipped(root, e, options));

    for entry in walker {
        match entry {
            Err(error) => {
                let path = error.path().map_or_else(String::new, |p| relative(root, p));
                result.errors.push((path, error.to_string()));
            }
            Ok(entry) if entry.file_type().is_file() => {
                let path = relative(root, entry.path());
                match fs::symlink_metadata(entry.path()) {
                    Ok(meta) => result.files.push(FileEntry {
                        relative_path: path,
                        size_bytes: meta.len(),
                        modified: meta
                            .modified()
                            .ok()
                            .and_then(|t| Timestamp::try_from(t).ok()),
                        created: meta
                            .created()
                            .ok()
                            .and_then(|t| Timestamp::try_from(t).ok()),
                        online_only: is_online_only(attributes(&meta)),
                    }),
                    Err(error) => result.errors.push((path, error.to_string())),
                }
            }
            Ok(_) => {}
        }
    }
    Ok(result)
}

fn skipped(root: &Path, entry: &DirEntry, options: &ScanOptions) -> bool {
    let hidden =
        fs::symlink_metadata(entry.path()).is_ok_and(|m| attributes(&m) & (HIDDEN | SYSTEM) != 0);
    let excluded = entry.file_type().is_dir() && {
        let path = relative(root, entry.path()).to_lowercase();
        options.excluded.iter().any(|x| x.to_lowercase() == path)
    };
    hidden || excluded
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Reading such a file would download it.
pub(crate) fn is_online_only(attributes: u32) -> bool {
    attributes & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
}

#[cfg(windows)]
pub(crate) fn attributes(meta: &fs::Metadata) -> u32 {
    std::os::windows::fs::MetadataExt::file_attributes(meta)
}

#[cfg(not(windows))]
pub(crate) fn attributes(_: &fs::Metadata) -> u32 {
    0
}
