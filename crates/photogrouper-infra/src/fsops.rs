//! The few file operations organizing needs, behind a trait so that tests can
//! make any of them fail (spec task P3-2). Nothing here can overwrite a file.
//! `remove_file` is for `organize`, after it has verified another copy, and for
//! `delete`, after the user has confirmed; `recycle` is for `delete` alone.

use std::{
    fs::{self, File},
    io,
    path::Path,
    time::SystemTime,
};

use sha2::{Digest, Sha256};

use crate::scan::{attributes, is_online_only};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat {
    pub size: u64,
    /// Nanoseconds since 1970.
    pub modified: u64,
    pub is_dir: bool,
    /// A junction or symbolic link. Cloud placeholders are not links.
    pub is_link: bool,
    pub online_only: bool,
}

pub trait FileSystem {
    /// `None` if nothing is there. Never follows a link.
    fn stat(&self, path: &Path) -> io::Result<Option<Stat>>;
    fn hash(&self, path: &Path) -> io::Result<[u8; 32]>;
    fn create_dir(&self, path: &Path) -> io::Result<()>;
    /// Renames within one volume, failing if the target exists.
    fn move_file(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// Copies to a new file and flushes it to disk, keeping times, attributes,
    /// and alternate streams. Fails if the target exists.
    fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_file(&self, path: &Path) -> io::Result<()>;
    /// Bytes available to this user on the drive holding `folder`.
    fn free_space(&self, folder: &Path) -> io::Result<u64>;
    /// Fails unless the folder is empty.
    fn remove_empty_dir(&self, path: &Path) -> io::Result<()>;
    /// Moves a file to the Recycle Bin, never erasing it instead.
    fn recycle(&self, _path: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct RealFs;

impl FileSystem for RealFs {
    fn stat(&self, path: &Path) -> io::Result<Option<Stat>> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let modified = meta
            .modified()?
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        Ok(Some(Stat {
            size: meta.len(),
            modified,
            is_dir: meta.is_dir(),
            is_link: meta.file_type().is_symlink(),
            online_only: is_online_only(attributes(&meta)),
        }))
    }

    fn hash(&self, path: &Path) -> io::Result<[u8; 32]> {
        let mut hash = Sha256::new();
        let mut file = File::open(path)?;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let read = io::Read::read(&mut file, &mut buffer)?;
            if read == 0 {
                return Ok(hash.finalize().into());
            }
            hash.update(&buffer[..read]);
        }
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        fs::create_dir(path)
    }

    fn move_file(&self, from: &Path, to: &Path) -> io::Result<()> {
        move_no_replace(from, to)
    }

    fn copy_new(&self, from: &Path, to: &Path) -> io::Result<()> {
        copy_no_replace(from, to)?;
        keep_times_and_flush(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        let read_only = fs::metadata(path)?.permissions().readonly();
        if read_only {
            set_read_only(path, false)?;
        }
        fs::remove_file(path).inspect_err(|_| {
            if read_only {
                let _ = set_read_only(path, true);
            }
        })
    }

    fn free_space(&self, folder: &Path) -> io::Result<u64> {
        free_space(folder)
    }

    fn remove_empty_dir(&self, path: &Path) -> io::Result<()> {
        fs::remove_dir(path)
    }

    fn recycle(&self, path: &Path) -> io::Result<()> {
        crate::recycle::recycle(path)
    }
}

/// Whether two absolute paths start with the same drive or share. A volume
/// mounted inside a folder is not seen here; the move itself detects that.
pub fn same_volume(a: &Path, b: &Path) -> bool {
    let prefix = |p: &Path| {
        p.components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
    };
    prefix(a) == prefix(b)
}

fn set_read_only(path: &Path, read_only: bool) -> io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_readonly(read_only);
    fs::set_permissions(path, permissions)
}

/// The Windows copy keeps the modified time but not the created time.
fn keep_times_and_flush(from: &Path, to: &Path) -> io::Result<()> {
    let source = fs::metadata(from)?;
    let mut times = fs::FileTimes::new().set_modified(source.modified()?);
    #[cfg(windows)]
    if let Ok(created) = source.created() {
        times = std::os::windows::fs::FileTimesExt::set_created(times, created);
    }
    // A read-only copy cannot be opened for writing.
    let read_only = fs::metadata(to)?.permissions().readonly();
    if read_only {
        set_read_only(to, false)?;
    }
    let file = fs::OpenOptions::new().write(true).open(to)?;
    file.set_times(times)?;
    file.sync_all()?;
    drop(file);
    if read_only {
        set_read_only(to, true)?;
    }
    Ok(())
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn copy_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use windows::{
        Win32::Storage::FileSystem::{COPY_FILE_FAIL_IF_EXISTS, CopyFileExW},
        core::PCWSTR,
    };

    let (from, to) = (long_path(from), long_path(to));
    // SAFETY: both buffers are NUL-terminated and outlive the call.
    unsafe {
        CopyFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            None,
            None,
            None,
            COPY_FILE_FAIL_IF_EXISTS,
        )
    }
    .map_err(os_error)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn free_space(folder: &Path) -> io::Result<u64> {
    use windows::{Win32::Storage::FileSystem::GetDiskFreeSpaceExW, core::PCWSTR};

    let folder = long_path(folder);
    let mut available = 0;
    // SAFETY: the path is NUL-terminated and `available` outlives the call.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(folder.as_ptr()), Some(&mut available), None, None) }
        .map_err(os_error)?;
    Ok(available)
}

/// Keeps the Windows error code, so that "different drive" can be recognised.
#[cfg(windows)]
fn os_error(error: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(error.code().0 & 0xFFFF)
}

/// `MoveFileExW` with neither `REPLACE_EXISTING` nor `COPY_ALLOWED`: an
/// existing target or a different volume makes it fail.
#[cfg(windows)]
#[allow(unsafe_code)]
fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use windows::{
        Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW},
        core::PCWSTR,
    };

    let (from, to) = (long_path(from), long_path(to));
    // SAFETY: both buffers are NUL-terminated and outlive the call.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(os_error)
}

/// Lifts the 260-character limit for absolute paths.
#[cfg(windows)]
fn long_path(path: &Path) -> Vec<u16> {
    let text = path.to_string_lossy().replace('/', "\\");
    let prefixed = if text.starts_with(r"\\?\") {
        text
    } else if let Some(share) = text.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{share}")
    } else if path.is_absolute() {
        format!(r"\\?\{text}")
    } else {
        text
    };
    prefixed.encode_utf16().chain([0]).collect()
}

#[cfg(not(windows))]
fn move_no_replace(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(windows))]
fn copy_no_replace(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(not(windows))]
fn free_space(_: &Path) -> io::Result<u64> {
    Err(io::ErrorKind::Unsupported.into())
}
