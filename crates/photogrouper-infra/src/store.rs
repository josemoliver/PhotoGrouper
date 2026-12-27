//! Atomic, versioned JSON files for app data (spec section 13.2).
//! These functions replace files and must never be pointed at a photo folder.

use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const FORMAT_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Envelope<T> {
    version: u32,
    data: T,
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(suffix);
    name.into()
}

/// Writes a temporary file, flushes it, then swaps it in, keeping one `.bak`.
#[allow(clippy::disallowed_methods)] // app data only: replacing is intended
pub fn save<T: Serialize>(path: &Path, data: &T) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = with_suffix(path, ".tmp");
    let mut file = File::create(&temporary)?;
    file.write_all(&serde_json::to_vec(&Envelope {
        version: FORMAT_VERSION,
        data,
    })?)?;
    file.sync_all()?;
    drop(file);
    // Only a readable file may replace the backup.
    if read_file::<serde_json::Value>(path).is_ok() {
        fs::copy(path, with_suffix(path, ".bak"))?;
    }
    fs::rename(&temporary, path)
}

/// Falls back to the backup if the main file is missing or damaged.
pub fn load<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    read_file(path).or_else(|error| {
        if error.kind() == io::ErrorKind::Unsupported {
            return Err(error);
        }
        read_file(&with_suffix(path, ".bak")).map_err(|_| error)
    })
}

fn read_file<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    let envelope: Envelope<serde_json::Value> = serde_json::from_slice(&fs::read(path)?)?;
    if envelope.version > FORMAT_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "written by a newer version of PhotoGrouper",
        ));
    }
    Ok(serde_json::from_value(envelope.data)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_loads_and_recovers_from_a_damaged_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.json");
        save(&path, &vec![1]).unwrap();
        save(&path, &vec![2]).unwrap();
        assert_eq!(load::<Vec<i32>>(&path).unwrap(), [2]);

        fs::write(&path, b"{\"vers").unwrap();
        assert_eq!(load::<Vec<i32>>(&path).unwrap(), [1]);

        // Saving over a damaged file must not destroy the good backup.
        save(&path, &vec![3]).unwrap();
        fs::write(&path, b"").unwrap();
        assert_eq!(load::<Vec<i32>>(&path).unwrap(), [1]);
    }

    #[test]
    fn a_newer_format_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace.json");
        fs::write(&path, br#"{"version":99,"data":[]}"#).unwrap();
        assert_eq!(
            load::<Vec<i32>>(&path).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }
}
