//! Folders kept in step with a phone or a cloud service. Removing a file from
//! one also removes it elsewhere, which the user must be told first.

use std::{
    env,
    path::{Path, PathBuf},
};

use windows::Storage::Provider::StorageProviderSyncRootManager;

#[derive(Debug, Clone, PartialEq)]
pub struct SyncFolder {
    pub service: String,
    pub path: PathBuf,
}

/// The sync folders registered with Windows (OneDrive, Dropbox, iCloud Drive,
/// Phone Link and others), plus OneDrive as named by the environment. A service
/// that registers nothing, such as a virtual drive, is not listed.
pub fn sync_folders() -> Vec<SyncFolder> {
    let mut folders = registered().unwrap_or_default();
    folders.extend(env::var_os("OneDrive").map(|path| SyncFolder {
        service: "OneDrive".into(),
        path: path.into(),
    }));
    folders
}

fn registered() -> windows::core::Result<Vec<SyncFolder>> {
    let mut folders = Vec::new();
    for root in StorageProviderSyncRootManager::GetCurrentSyncRoots()? {
        // One entry that cannot be read must not hide the others.
        let entry = || -> windows::core::Result<SyncFolder> {
            Ok(SyncFolder {
                service: root.DisplayNameResource()?.to_string(),
                path: root.Path()?.Path()?.to_os_string().into(),
            })
        };
        folders.extend(entry().ok());
    }
    Ok(folders)
}

/// Windows paths are case-insensitive.
fn within(path: &Path, folder: &Path) -> bool {
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    lower(path).starts_with(lower(folder))
}

/// The innermost sync folder holding `path`.
pub fn containing<'a>(folders: &'a [SyncFolder], path: &Path) -> Option<&'a SyncFolder> {
    folders
        .iter()
        .filter(|f| within(path, &f.path))
        .min_by_key(|f| std::cmp::Reverse(f.path.as_os_str().len()))
}

/// The service whose folder a move from `from` to `to` would leave.
pub fn leaving<'a>(folders: &'a [SyncFolder], from: &Path, to: &Path) -> Option<&'a str> {
    containing(folders, from)
        .filter(|f| !within(to, &f.path))
        .map(|f| f.service.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_out_of_any_sync_folder_is_noticed() {
        let folders = [
            SyncFolder {
                service: "Dropbox".into(),
                path: r"C:\Users\a\Dropbox".into(),
            },
            SyncFolder {
                service: "Phone".into(),
                path: r"C:\Users\a\CrossDevice\Phone".into(),
            },
        ];
        let from = Path::new(r"c:\users\a\dropbox\Camera Uploads");
        assert_eq!(
            leaving(&folders, from, Path::new(r"D:\Photos")),
            Some("Dropbox")
        );
        assert_eq!(
            leaving(&folders, from, Path::new(r"C:\Users\a\Dropbox\Trips")),
            None
        );
        assert_eq!(
            containing(&folders, Path::new(r"C:\Users\a\Dropbox old")),
            None
        );
    }

    /// Prints what Windows reports on this computer.
    #[test]
    #[ignore = "depends on the services installed"]
    fn lists_the_sync_folders_on_this_computer() {
        println!("{:#?}", sync_folders());
    }
}
