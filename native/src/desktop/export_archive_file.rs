//! Stage under the consented directory object. Publish by basename on the
//! same open file; neither publication nor cleanup resolves a DOS path again.
use crate::desktop::record_entry::codec::{self, Format};
use std::{
    fs::File,
    io::{self, Write},
    mem::{offset_of, size_of},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::core::PWSTR;
use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::*;
use windows::Win32::Foundation::{
    RtlNtStatusToDosError, HANDLE, NTSTATUS, OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE, UNICODE_STRING,
};
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_ACCESS_RIGHTS, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    FILE_SHARE_MODE,
};
use windows::Win32::System::Com::CoCreateGuid;
use windows::Win32::System::IO::IO_STATUS_BLOCK;

fn status(s: NTSTATUS) -> io::Result<()> {
    if s.0 >= 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(s) } as i32,
        ))
    }
}

pub(in crate::desktop) struct Staged {
    file: File,
    published: bool,
    recording: Option<Format>,
}
impl Staged {
    pub(in crate::desktop) fn prepare_recording(
        directory: &File,
        source: otter_runtime::record_session::Recording,
        choice: crate::desktop::record_entry::codec::Choice,
        cancel: &AtomicBool,
    ) -> io::Result<Self> {
        Self::prepare_recording_with_sync(directory, source, choice, cancel, File::sync_all)
    }
    pub(in crate::desktop) fn prepare_direct_mp4(
        directory: &File,
        source: &mut otter_runtime::record_session::Recording,
        cancel: &AtomicBool,
    ) -> io::Result<Self> {
        Self::prepare_movie(directory, Format::Mp4, cancel, File::sync_all, |out| {
            codec::copy_direct_mp4(source, out, cancel)
        })
    }
    fn prepare_recording_with_sync(
        directory: &File,
        source: otter_runtime::record_session::Recording,
        choice: crate::desktop::record_entry::codec::Choice,
        cancel: &AtomicBool,
        sync: impl FnOnce(&File) -> io::Result<()>,
    ) -> io::Result<Self> {
        Self::prepare_movie(directory, choice.format, cancel, sync, |out| {
            codec::encode(source, out, choice, cancel)
        })
    }
    fn prepare_movie(
        directory: &File,
        format: Format,
        cancel: &AtomicBool,
        sync: impl FnOnce(&File) -> io::Result<()>,
        encode: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> io::Result<Self> {
        if cancel.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "recording export cancelled",
            ));
        }
        let mut staged = Self::recording_file(directory)?;
        encode(&mut staged.file)?;
        sync(&staged.file)?;
        if cancel.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "recording export cancelled",
            ));
        }
        staged.recording = Some(format);
        Ok(staged)
    }
    #[cfg(test)]
    pub(in crate::desktop) fn commit_recording(self) -> io::Result<()> {
        self.commit_recording_named("Recording", &AtomicBool::new(false))
            .map(drop)
    }
    pub(in crate::desktop) fn commit_recording_named(
        mut self,
        stem: &str,
        cancel: &AtomicBool,
    ) -> io::Result<std::path::PathBuf> {
        let name = self
            .link_recording_named_with(stem, cancel, |name| self.publish_name(name, true))
            .map_err(|err| match err.raw_os_error() {
                Some(1 | 50) => io::Error::new(
                    io::ErrorKind::Unsupported,
                    crate::ui_text::text("record-link-unsupported"),
                ),
                _ => err,
            })?;
        self.published = true;
        Ok(name)
    }
    // Check cancellation before every native link attempt, including collisions.
    // A successful link commits even if cancellation arrives immediately after it.
    #[cfg(test)]
    fn commit_recording_with(
        mut self,
        cancel: &AtomicBool,
        mut link: impl FnMut(&Self, &Path) -> io::Result<()>,
    ) -> io::Result<()> {
        self.link_recording_with(cancel, |name| link(&self, name))
            .map_err(|err| match err.raw_os_error() {
                Some(1 | 50) => io::Error::new(
                    io::ErrorKind::Unsupported,
                    crate::ui_text::text("record-link-unsupported"),
                ),
                _ => err,
            })?;
        self.published = true;
        Ok(())
    }
    #[cfg(test)]
    fn link_recording_with(
        &self,
        cancel: &AtomicBool,
        link: impl FnMut(&Path) -> io::Result<()>,
    ) -> io::Result<()> {
        self.link_recording_named_with("Recording", cancel, link)
            .map(drop)
    }
    fn link_recording_named_with(
        &self,
        stem: &str,
        cancel: &AtomicBool,
        link: impl FnMut(&Path) -> io::Result<()>,
    ) -> io::Result<std::path::PathBuf> {
        let (_, name) = crate::file_naming::allocate::allocate_with(
            Path::new(""),
            stem,
            Some(
                self.recording
                    .ok_or_else(|| io::Error::other("not a completed recording"))?
                    .extension(),
            ),
            cancel,
            link,
        )?;
        Ok(name)
    }
    fn recording_file(directory: &File) -> io::Result<Self> {
        // This creation option belongs to the temporary NAME for its entire
        // lifetime. A crash on either side of the final hard-link creation
        // removes that name. Never clear disposition or rename a pending file.
        Self::open(
            directory,
            FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE,
            FILE_DELETE_ON_CLOSE,
        )
    }
    pub(in crate::desktop) fn new(directory: &File) -> io::Result<Self> {
        Self::open(
            directory,
            FILE_GENERIC_WRITE | DELETE,
            NTCREATEFILE_CREATE_OPTIONS(0),
        )
    }
    fn open(
        directory: &File,
        access: FILE_ACCESS_RIGHTS,
        lifetime: NTCREATEFILE_CREATE_OPTIONS,
    ) -> io::Result<Self> {
        let id = unsafe { CoCreateGuid() }?;
        let mut name: Vec<_> = format!(".otter-archive-{id:?}.tmp")
            .encode_utf16()
            .collect();
        let length = u16::try_from(name.len() * 2).expect("GUID filename fits UNICODE_STRING");
        let name = UNICODE_STRING {
            Buffer: PWSTR(name.as_mut_ptr()),
            Length: length,
            MaximumLength: length,
        };
        let attributes = OBJECT_ATTRIBUTES {
            Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: HANDLE(directory.as_raw_handle()),
            ObjectName: &name,
            Attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
            ..Default::default()
        };
        let mut handle = HANDLE::default();
        let mut ios = IO_STATUS_BLOCK::default();
        status(unsafe {
            NtCreateFile(
                &mut handle,
                access,
                &attributes,
                &mut ios,
                None,
                FILE_ATTRIBUTE_NORMAL,
                FILE_SHARE_MODE(0),
                FILE_CREATE,
                FILE_NON_DIRECTORY_FILE
                    | FILE_OPEN_REPARSE_POINT
                    | FILE_SYNCHRONOUS_IO_NONALERT
                    | lifetime,
                None,
                0,
            )
        })?;
        Ok(Self {
            file: unsafe { File::from_raw_handle(handle.0) },
            published: false,
            recording: None,
        })
    }

    pub(super) fn publish(self, bytes: &[u8], stem: &str, cancel: &AtomicBool) -> io::Result<()> {
        self.publish_bytes(bytes, stem, "png", cancel)
    }
    pub(super) fn publish_bytes(
        self,
        bytes: &[u8],
        stem: &str,
        extension: &str,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        self.publish_incremented(bytes, stem, extension, cancel)
            .map(drop)
    }

    pub(in crate::desktop) fn publish_incremented(
        self,
        bytes: &[u8],
        stem: &str,
        extension: &str,
        cancel: &AtomicBool,
    ) -> io::Result<std::path::PathBuf> {
        self.publish_stream(&mut &*bytes, stem, extension, cancel)
    }

    pub(in crate::desktop) fn publish_stream(
        mut self,
        source: &mut impl io::Read,
        stem: &str,
        extension: &str,
        cancel: &AtomicBool,
    ) -> io::Result<std::path::PathBuf> {
        let mut chunk = [0; 64 * 1024];
        loop {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "archive copy cancelled",
                ));
            }
            let n = source.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            self.file.write_all(&chunk[..n])?;
        }
        self.file.sync_all()?;
        self.commit_incremented(stem, extension, cancel)
    }

    pub(in crate::desktop) fn commit_incremented(
        mut self,
        stem: &str,
        extension: &str,
        cancel: &AtomicBool,
    ) -> io::Result<std::path::PathBuf> {
        let (_, name) = crate::file_naming::allocate::allocate_with(
            Path::new(""),
            stem,
            Some(extension),
            cancel,
            |name| self.publish_name(name, false),
        )?;
        self.published = true;
        Ok(name)
    }

    /// Write and sync on the worker. The UI still owns the final privacy decision.
    pub(in crate::desktop) fn stage_bytes(
        mut self,
        bytes: &[u8],
        cancel: &AtomicBool,
    ) -> io::Result<Self> {
        for chunk in bytes.chunks(65536) {
            if cancel.load(Ordering::Acquire) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            self.file.write_all(chunk)?;
        }
        self.file.sync_all()?;
        Ok(self)
    }
    pub(in crate::desktop) fn commit_exact(mut self, name: &Path) -> io::Result<()> {
        self.publish_name(name, false)?;
        self.published = true;
        Ok(())
    }
    fn publish_name(&self, name: &Path, link: bool) -> io::Result<()> {
        if name.file_name() != Some(name.as_os_str()) || name.as_os_str().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Expected an archive basename",
            ));
        }
        let wide: Vec<_> = name.as_os_str().encode_wide().collect();
        let offset = offset_of!(FILE_RENAME_INFORMATION, FileName);
        const {
            assert!(
                offset_of!(FILE_LINK_INFORMATION, FileName)
                    == offset_of!(FILE_RENAME_INFORMATION, FileName)
            );
            assert!(
                offset_of!(FILE_LINK_INFORMATION, FileNameLength)
                    == offset_of!(FILE_RENAME_INFORMATION, FileNameLength)
            );
            assert!(size_of::<FILE_LINK_INFORMATION>() == size_of::<FILE_RENAME_INFORMATION>());
        }
        let size = (offset + 2 * wide.len()).max(size_of::<FILE_RENAME_INFORMATION>());
        let mut buf = vec![0usize; size.div_ceil(size_of::<usize>())];
        let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
        // Null RootDirectory + a single basename retains the source's parent;
        // a zero ReplaceIfExists reserves the first available name atomically.
        unsafe {
            (*info).FileNameLength = (2 * wide.len()) as u32;
            let tail = buf.as_mut_ptr().cast::<u8>().add(offset).cast::<u16>();
            std::ptr::copy_nonoverlapping(wide.as_ptr(), tail, wide.len());
            status(NtSetInformationFile(
                HANDLE(self.file.as_raw_handle()),
                &mut IO_STATUS_BLOCK::default(),
                info.cast(),
                size as u32,
                if link {
                    FileLinkInformation
                } else {
                    FileRenameInformation
                },
            ))
        }
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "record_publish_exit_tests.rs"]
mod recording_exit;
impl Drop for Staged {
    fn drop(&mut self) {
        if !self.published {
            // Never remove by name: another process might have reused it.
            let _ = otter_media::session_file_rename::retire(&self.file);
        }
    }
}
