//! Thumbnails from the Windows Shell, which handles HEIC, TIFF, and EXIF
//! orientation. Cached as JPEG in app data. Source files are only read.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

use crate::workspace::hex_hash;

/// Returns JPEG bytes. For an online-only file only an already cached
/// thumbnail is used, so nothing is downloaded.
pub fn thumbnail(cache: &Path, photo: &Path, size: u32, online_only: bool) -> io::Result<Vec<u8>> {
    let meta = fs::metadata(photo)?;
    let modified = meta
        .modified()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let key = hex_hash(&[
        photo.to_string_lossy().as_bytes(),
        &meta.len().to_le_bytes(),
        &modified.as_nanos().to_le_bytes(),
        &size.to_le_bytes(),
    ]);
    let cached = cache.join(format!("{key}.jpg"));
    if let Ok(bytes) = fs::read(&cached) {
        return Ok(bytes);
    }
    let bytes = shell::render(photo, size, online_only)?;
    // The cache is optional: a write failure must not hide the picture.
    let _ = write_cache(&cached, &bytes);
    Ok(bytes)
}

fn write_cache(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    File::create(path)?.write_all(bytes)
}

/// Deletes the oldest cached thumbnails until the cache fits.
pub fn prune(cache: &Path, limit_bytes: u64) -> io::Result<()> {
    let mut files: Vec<(SystemTime, u64, PathBuf)> = fs::read_dir(cache)?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let meta = entry.metadata().ok()?;
            let is_ours = entry.path().extension().is_some_and(|e| e == "jpg");
            (meta.is_file() && is_ours).then(|| (meta.modified().ok(), meta.len(), entry.path()))
        })
        .filter_map(|(modified, len, path)| Some((modified?, len, path)))
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, len, path) in files {
        if total <= limit_bytes {
            break;
        }
        fs::remove_file(path)?;
        total -= len;
    }
    Ok(())
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod shell {
    use std::{io, os::windows::ffi::OsStrExt, path::Path};

    use windows::{
        Win32::{
            Foundation::SIZE,
            Graphics::Gdi::{
                BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
                GetDIBits, GetObjectW, HBITMAP, ReleaseDC,
            },
            System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
            UI::Shell::{
                IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_INCACHEONLY,
                SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY,
            },
        },
        core::PCWSTR,
    };

    /// Balances `CoInitializeEx` on whatever thread renders.
    struct Com(bool);

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: paired with the successful initialisation below.
                unsafe { CoUninitialize() }
            }
        }
    }

    /// Frees the GDI bitmap on every path out.
    struct Bitmap(HBITMAP);

    impl Drop for Bitmap {
        fn drop(&mut self) {
            // SAFETY: the handle is owned and not selected into any context.
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }

    pub fn render(path: &Path, size: u32, cache_only: bool) -> io::Result<Vec<u8>> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut flags = SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY;
        if cache_only {
            flags |= SIIGBF_INCACHEONLY;
        }
        // SAFETY: `wide` is NUL-terminated and outlives the call; COM objects
        // are released before `_com` is dropped because it is declared first.
        unsafe {
            let _com = Com(CoInitializeEx(None, COINIT_MULTITHREADED).is_ok());
            let item: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).map_err(to_io)?;
            let edge = size as i32;
            let bitmap = Bitmap(
                item.GetImage(SIZE { cx: edge, cy: edge }, flags)
                    .map_err(to_io)?,
            );
            encode(&bitmap)
        }
    }

    unsafe fn encode(bitmap: &Bitmap) -> io::Result<Vec<u8>> {
        let mut info = BITMAP::default();
        // SAFETY: the buffer is exactly one `BITMAP`.
        let read = unsafe {
            GetObjectW(
                bitmap.0.into(),
                size_of::<BITMAP>() as i32,
                Some((&raw mut info).cast()),
            )
        };
        let (width, height) = (info.bmWidth, info.bmHeight);
        if read == 0 || width <= 0 || height <= 0 || width > 8192 || height > 8192 {
            return Err(io::Error::other("unexpected thumbnail bitmap"));
        }
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        // SAFETY: `pixels` holds `height` rows of `width` 32-bit pixels.
        let lines = unsafe {
            let screen = GetDC(None);
            let lines = GetDIBits(
                screen,
                bitmap.0,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &raw mut header,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, screen);
            lines
        };
        if lines != height {
            return Err(io::Error::other("could not read the thumbnail"));
        }
        let mut jpeg = Vec::new();
        jpeg_encoder::Encoder::new(&mut jpeg, 85)
            .encode(
                &pixels,
                width as u16,
                height as u16,
                jpeg_encoder::ColorType::Bgra,
            )
            .map_err(io::Error::other)?;
        Ok(jpeg)
    }

    fn to_io(error: windows::core::Error) -> io::Error {
        io::Error::other(error.message())
    }
}

#[cfg(not(windows))]
mod shell {
    pub fn render(_: &std::path::Path, _: u32, _: bool) -> std::io::Result<Vec<u8>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn renders_caches_and_prunes_without_touching_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("red.jpg");
        let pixels: Vec<u8> = [200u8, 30, 30].repeat(64 * 48);
        jpeg_encoder::Encoder::new_file(&source, 90)
            .unwrap()
            .encode(&pixels, 64, 48, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        let before = fs::read(&source).unwrap();
        let cache = dir.path().join("cache");

        let thumb = thumbnail(&cache, &source, 32, false).unwrap();
        assert_eq!(&thumb[..2], [0xff, 0xd8]);
        assert_eq!(thumbnail(&cache, &source, 32, false).unwrap(), thumb);
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);
        assert_eq!(fs::read(&source).unwrap(), before);

        prune(&cache, 0).unwrap();
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
    }
}
