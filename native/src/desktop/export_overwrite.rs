//! One explicit, single-image export. Keep the selected file open from IDOK
//! through publication; a path alone never authorizes replacing a later writer.
use crate::{
    desktop::{
        export_image_autosave::{grant, Target},
        export_job::Outcome,
    },
    session_file_rename::retire,
    ui_text::{format, text},
};
use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::Wdk::Storage::FileSystem::{
    FileRenameInformation, NtSetInformationFile, FILE_RENAME_INFORMATION,
};
use windows::Win32::{
    Foundation::{RtlNtStatusToDosError, GENERIC_READ, HANDLE},
    Storage::FileSystem::{
        GetFileInformationByHandle, GetFileType, BY_HANDLE_FILE_INFORMATION, DELETE,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_TYPE_DISK,
    },
    System::{Com::CoCreateGuid, IO::IO_STATUS_BLOCK},
};

pub(in crate::desktop::export_job::options_panel) struct Overwrite {
    path: PathBuf,
    original: Option<File>,
    target: Arc<Target>,
}

impl Overwrite {
    pub(super) fn capture(path: &Path) -> Result<Self, &'static str> {
        let invalid = text("export-path-invalid");
        otter_core::cli_protocol::validate_local_abs_path(path.to_str().ok_or(invalid)?)
            .map_err(|_| invalid)?;
        let target = grant(path.parent().ok_or(invalid)?).map_err(|_| invalid)?;
        let _pins = target.pin_directories().map_err(|_| invalid)?;
        let original = lock_original(path).map_err(|_| text("export-overwrite-unavailable"))?;
        Ok(Self {
            path: path.to_owned(),
            original,
            target,
        })
    }

    pub(in crate::desktop::export_job::options_panel) fn publish(
        self,
        path: &Path,
        bytes: &[u8],
        stop: &AtomicBool,
    ) -> Result<Outcome, String> {
        if self.path != path {
            return Err(text("export-path-invalid").into());
        }
        let name = Path::new(path.file_name().ok_or(text("export-path-invalid"))?);
        let stage = self
            .target
            .begin_file()
            .and_then(|s| s.stage_bytes(bytes, stop))
            .map_err(|e| e.to_string())?;
        let _pins = self.target.pin_directories().map_err(|e| e.to_string())?;
        let publish = || {
            if stop.load(Ordering::Acquire) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            stage.commit_exact(name)
        };
        let Some(original) = self.original.as_ref() else {
            // Missing at confirmation is create-only, even with the box checked.
            publish().map_err(|e| e.to_string())?;
            return Ok(Outcome::Saved);
        };
        let id = unsafe { CoCreateGuid() }.map_err(|e| e.to_string())?;
        let mut recovery = self.target.path().join(format!(".otter-recovery-{id:?}"));
        if let Some(extension) = name.extension() {
            recovery.as_mut_os_string().push(".");
            recovery.as_mut_os_string().push(extension);
        }
        if stop.load(Ordering::Acquire) {
            return Err(io::Error::from(io::ErrorKind::Interrupted).to_string());
        }
        replace(original, path, &recovery, publish)
    }
}

// No full-image read or unbounded baseline allocation on the dialog thread.
// Denying write/delete sharing also rejects an already-open competing writer.
fn lock_original(path: &Path) -> io::Result<Option<File>> {
    let file = match OpenOptions::new()
        .read(true)
        .access_mode(GENERIC_READ.0 | DELETE.0)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let handle = HANDLE(file.as_raw_handle());
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(handle, &mut info) }?;
    if unsafe { GetFileType(handle) } != FILE_TYPE_DISK || !single_writable_file(&info) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(Some(file))
}

fn single_writable_file(info: &BY_HANDLE_FILE_INFORMATION) -> bool {
    let rejected =
        FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_REPARSE_POINT;
    info.dwFileAttributes & rejected.0 == 0 && info.nNumberOfLinks == 1
}

// A DOS-path rename reopens the directory for write, conflicting with the
// anti-reparse lease. Like the staged publication, use only a sibling basename
// on the already locked handle, without releasing that lease for rollback.
fn rename_sibling(file: &File, destination: &Path) -> io::Result<()> {
    let name = destination.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let wide: Vec<_> = name.encode_wide().collect();
    if wide.len() > 255 || wide.contains(&0) || wide.contains(&(b':' as u16)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let offset = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    let size = (offset + wide.len() * 2).max(size_of::<FILE_RENAME_INFORMATION>());
    let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
    // Aligned, zero-filled storage leaves ReplaceIfExists and RootDirectory
    // clear. FileName is an inline, variable-length UTF-16 tail.
    unsafe {
        let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
        (*info).FileNameLength = (wide.len() * 2) as u32;
        let tail = storage.as_mut_ptr().cast::<u8>().add(offset).cast::<u16>();
        std::ptr::copy_nonoverlapping(wide.as_ptr(), tail, wide.len());
        let status = NtSetInformationFile(
            HANDLE(file.as_raw_handle()),
            &mut IO_STATUS_BLOCK::default(),
            info.cast(),
            size as u32,
            FileRenameInformation,
        );
        if status.0 < 0 {
            return Err(io::Error::from_raw_os_error(
                RtlNtStatusToDosError(status) as i32
            ));
        }
    }
    Ok(())
}

struct Restore<'a> {
    original: &'a File,
    path: &'a Path,
    armed: bool,
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if self.armed {
            // Unwind: never clobber an intervening file, even to restore the old one.
            let _ = rename_sibling(self.original, self.path);
        }
    }
}

// As in session_file_replace, the two renames are not atomic as a pair. The
// recovery name stays live until the *new* handle wins the exact basename.
fn replace(
    original: &File,
    path: &Path,
    recovery: &Path,
    publish: impl FnOnce() -> io::Result<()>,
) -> Result<Outcome, String> {
    rename_sibling(original, recovery).map_err(|e| e.to_string())?;
    let mut restore = Restore {
        original,
        path,
        armed: true,
    };
    let result = publish();
    restore.armed = false;
    match result {
        Ok(()) => match retire(original) {
            Ok(()) => Ok(Outcome::Saved),
            Err(error) => Ok(Outcome::Warning(format(
                "export-overwrite-retained",
                &[
                    ("path", recovery.display().to_string().into()),
                    ("error", error.to_string().into()),
                ],
            ))),
        },
        Err(error) => match rename_sibling(original, path) {
            Ok(()) => Err(error.to_string()),
            Err(restore_error) => Err(format(
                "export-overwrite-recovery",
                &[
                    ("path", recovery.display().to_string().into()),
                    ("error", format!("{error} ({restore_error})").into()),
                ],
            )),
        },
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "export_overwrite_tests.rs"]
mod tests;
