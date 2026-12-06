//! Check the kernel I/O mode before adopting inherited endpoints; do not treat arbitrary stdin as an overlapped pipe.
use super::*;
use windows::{
    Wdk::Storage::FileSystem::{
        FileModeInformation, NtQueryInformationFile, FILE_MODE_INFORMATION,
        FILE_SYNCHRONOUS_IO_ALERT, FILE_SYNCHRONOUS_IO_NONALERT,
    },
    Win32::{
        Storage::FileSystem::{GetFileType, FILE_TYPE_PIPE},
        System::Pipes::{GetNamedPipeInfo, PIPE_TYPE_MESSAGE},
    },
};

impl Pipe {
    pub fn adopt(handle: OwnedHandle) -> io::Result<Self> {
        let raw = HANDLE(handle.as_raw_handle());
        unsafe {
            if GetFileType(raw) != FILE_TYPE_PIPE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Recovery endpoint is not a pipe",
                ));
            }
            let mut flags = windows::Win32::System::Pipes::NAMED_PIPE_MODE::default();
            GetNamedPipeInfo(raw, Some(&mut flags), None, None, None).map_err(io::Error::other)?;
            if flags.0 & PIPE_TYPE_MESSAGE.0 != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Recovery endpoint must be a byte pipe",
                ));
            }
            let mut mode = FILE_MODE_INFORMATION::default();
            let mut status = IO_STATUS_BLOCK::default();
            let result = NtQueryInformationFile(
                raw,
                &mut status,
                (&mut mode as *mut FILE_MODE_INFORMATION).cast(),
                std::mem::size_of_val(&mode) as u32,
                FileModeInformation,
            );
            // Even if the query returns pending, wait until the kernel no longer holds the stack output buffer.
            let result = if result == STATUS_PENDING {
                if WaitForSingleObject(raw, INFINITE) != WAIT_OBJECT_0 {
                    // OwnedHandle remains alive with no external close, so this wait should not normally fail.
                    // If completion cannot be confirmed, the stack memory borrowed by the kernel must not be released.
                    std::process::abort();
                }
                status.Anonymous.Status
            } else {
                result
            };
            result.ok().map_err(io::Error::other)?;
            if mode.Mode & (FILE_SYNCHRONOUS_IO_ALERT.0 | FILE_SYNCHRONOUS_IO_NONALERT.0) != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Recovery endpoint must support overlapped I/O",
                ));
            }
            Ok(Self { handle })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Pipes::CreatePipe;
    #[test]
    fn accepts_overlapped_pair_but_rejects_synchronous_pipe() {
        let (server, client) = Pipe::pair().unwrap();
        Pipe::adopt(server.into_handle()).unwrap();
        Pipe::adopt(client.into_handle()).unwrap();
        unsafe {
            let mut read = HANDLE::default();
            let mut write = HANDLE::default();
            CreatePipe(&mut read, &mut write, None, 0).unwrap();
            let read = OwnedHandle::from_raw_handle(read.0);
            let _write = OwnedHandle::from_raw_handle(write.0);
            let error = Pipe::adopt(read).err().expect("synchronous pipe");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert_eq!(
                error.to_string(),
                "Recovery endpoint must support overlapped I/O"
            );
        }
    }
}
