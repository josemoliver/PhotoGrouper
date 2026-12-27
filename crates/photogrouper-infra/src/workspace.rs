//! Where app data lives (spec section 13.2). Never inside a photo folder.

use std::{
    env, io,
    path::{Path, PathBuf},
};

use photogrouper_core::board::Saved;
use sha2::{Digest, Sha256};

use crate::store;

/// `%LOCALAPPDATA%\PhotoGrouper`, or `PHOTOGROUPER_DATA` when testing.
pub fn data_dir() -> io::Result<PathBuf> {
    if let Some(dir) = env::var_os("PHOTOGROUPER_DATA") {
        return Ok(dir.into());
    }
    env::var_os("LOCALAPPDATA")
        .map(|dir| PathBuf::from(dir).join("PhotoGrouper"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is not set"))
}

pub fn hex_hash(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hash.finalize()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub struct Workspace {
    file: PathBuf,
}

impl Workspace {
    pub fn for_folder(data: &Path, folder: &Path) -> Self {
        // Windows paths are case-insensitive.
        let key = folder.to_string_lossy().to_lowercase();
        let file = data
            .join("workspaces")
            .join(hex_hash(&[key.as_bytes()]))
            .join("workspace.json");
        Self { file }
    }

    /// Where this folder's move journals live.
    pub fn operations(&self) -> PathBuf {
        self.file.with_file_name("operations")
    }

    /// A record of what was deleted from this folder.
    pub fn deletions(&self) -> PathBuf {
        self.file.with_file_name("deletions.log")
    }

    /// A folder never opened before has no saved work.
    pub fn load(&self) -> io::Result<Saved> {
        match store::load(&self.file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Saved::default()),
            other => other,
        }
    }

    pub fn save(&self, saved: &Saved) -> io::Result<()> {
        store::save(&self.file, saved)
    }
}
