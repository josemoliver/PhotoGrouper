//! Sends one file to the Recycle Bin, or leaves it where it is.
//!
//! Where Windows cannot recycle a file (many network and removable drives, or a
//! bin that is turned off) its usual behaviour is to erase it instead. The
//! progress sink here is told beforehand which of the two will happen, and
//! stops anything that is not a move to the bin.

use std::{
    io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

#[cfg(windows)]
pub fn recycle(path: &Path) -> io::Result<()> {
    let path = path.to_path_buf();
    // The shell needs its own single-threaded apartment.
    std::thread::spawn(move || imp::recycle(&path))
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("the Recycle Bin failed")))
}

#[cfg(not(windows))]
pub fn recycle(_: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[derive(Default)]
struct Seen {
    refused: AtomicBool,
    binned: AtomicBool,
}

#[cfg(windows)]
#[allow(unsafe_code, non_snake_case)]
mod imp {
    use windows::{
        Win32::{
            Foundation::E_ABORT,
            System::Com::{
                CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            UI::Shell::{
                FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING,
                FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation,
                IFileOperationProgressSink, IFileOperationProgressSink_Impl, IShellItem,
                SHCreateItemFromParsingName, TSF_DELETE_RECYCLE_IF_POSSIBLE,
            },
        },
        core::{HRESULT, PCWSTR},
    };
    use windows_core::{Ref, implement};

    use super::{Arc, AtomicBool, Path, Relaxed, Seen, io};

    pub fn recycle(path: &Path) -> io::Result<()> {
        // SAFETY: paired with CoUninitialize on this thread, after every
        // interface has been dropped.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(other)?;
        let seen = Arc::new(Seen::default());
        let result = perform(path, seen.clone());
        // SAFETY: see above.
        unsafe { CoUninitialize() };

        let still_there = path.symlink_metadata().is_ok();
        if seen.refused.load(Relaxed) {
            return Err(io::Error::other(
                "Windows cannot put it in the Recycle Bin, so it was left alone",
            ));
        }
        result.map_err(other)?;
        if still_there {
            return Err(io::Error::other("Windows did not delete it"));
        }
        if !seen.binned.load(Relaxed) {
            return Err(io::Error::other(
                "it was removed, but Windows did not report it in the Recycle Bin",
            ));
        }
        Ok(())
    }

    fn perform(path: &Path, seen: Arc<Seen>) -> windows::core::Result<()> {
        // The shell does not accept forward slashes.
        let name: Vec<u16> = path
            .to_string_lossy()
            .replace('/', "\\")
            .encode_utf16()
            .chain([0])
            .collect();
        // SAFETY: `name` is NUL-terminated and outlives the call; the rest are
        // calls on interfaces created here.
        unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None)?;
            let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            operation.SetOperationFlags(
                FOF_ALLOWUNDO
                    | FOFX_RECYCLEONDELETE
                    | FOFX_EARLYFAILURE
                    | FOF_NOCONFIRMATION
                    | FOF_NOERRORUI
                    | FOF_SILENT
                    | FOF_WANTNUKEWARNING,
            )?;
            let sink: IFileOperationProgressSink = Sink(seen).into();
            operation.DeleteItem(&item, &sink)?;
            operation.PerformOperations()
        }
    }

    fn other(error: windows::core::Error) -> io::Error {
        io::Error::other(error.message())
    }

    #[implement(IFileOperationProgressSink)]
    struct Sink(Arc<Seen>);

    impl Sink_Impl {
        fn allow(flag: &AtomicBool) -> windows_core::Result<()> {
            flag.store(true, Relaxed);
            Err(E_ABORT.into())
        }
    }

    impl IFileOperationProgressSink_Impl for Sink_Impl {
        fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> windows_core::Result<()> {
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                return Self::allow(&self.0.refused);
            }
            Ok(())
        }

        fn PostDeleteItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            result: HRESULT,
            in_bin: Ref<IShellItem>,
        ) -> windows_core::Result<()> {
            if result.is_ok() && !in_bin.is_null() {
                self.0.binned.store(true, Relaxed);
            }
            Ok(())
        }

        fn StartOperations(&self) -> windows_core::Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _: HRESULT) -> windows_core::Result<()> {
            Ok(())
        }
        fn PreRenameItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: &PCWSTR,
        ) -> windows_core::Result<()> {
            Ok(())
        }
        fn PostRenameItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> windows_core::Result<()> {
            Ok(())
        }
        fn PreMoveItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
        ) -> windows_core::Result<()> {
            Ok(())
        }
        fn PostMoveItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> windows_core::Result<()> {
            Ok(())
        }
        fn PreCopyItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
        ) -> windows_core::Result<()> {
            Ok(())
        }
        fn PostCopyItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> windows_core::Result<()> {
            Ok(())
        }
        fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> windows_core::Result<()> {
            Ok(())
        }
        fn PostNewItem(
            &self,
            _: u32,
            _: Ref<IShellItem>,
            _: &PCWSTR,
            _: &PCWSTR,
            _: u32,
            _: HRESULT,
            _: Ref<IShellItem>,
        ) -> windows_core::Result<()> {
            Ok(())
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> windows_core::Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> windows_core::Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> windows_core::Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> windows_core::Result<()> {
            Ok(())
        }
    }
}
