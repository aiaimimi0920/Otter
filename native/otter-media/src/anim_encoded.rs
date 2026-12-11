//! Stable encoded sources. Only clipboard inputs own the complete payload in memory.
use crate::{
    anim_container_sniff::AnimFormat,
    anim_sequence::{check_cancel, check_encoded_size, invalid},
};
use otter_core::pixels::Pixels;
use sha2::{Digest, Sha256};
#[cfg(windows)]
use std::io::Read;
use std::io::{self, Write};

#[derive(Clone)]
pub(crate) enum Encoded {
    Memory(Pixels),
    #[cfg(windows)]
    Disk(std::sync::Arc<Disk>),
}

#[cfg(windows)]
pub(crate) struct Disk {
    file: std::sync::Mutex<std::fs::File>,
    len: u64,
}

#[cfg(windows)]
impl Disk {
    pub fn regular(file: &std::fs::File) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{GetFileType, FILE_TYPE_DISK},
        };
        if unsafe { GetFileType(HANDLE(file.as_raw_handle())) } != FILE_TYPE_DISK
            || !file.metadata()?.is_file()
        {
            return Err(invalid("Expected a regular animation file"));
        }
        Ok(())
    }

    pub fn reopen(file: &std::fs::File) -> io::Result<std::fs::File> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        use windows::Win32::{
            Foundation::{GENERIC_READ, HANDLE},
            Storage::FileSystem::{ReOpenFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ},
        };
        // A new file object has its own cursor; it denies writes and deletion on
        // the already selected file identity, without resolving the path again.
        let handle = unsafe {
            ReOpenFile(
                HANDLE(file.as_raw_handle()),
                GENERIC_READ.0,
                FILE_SHARE_READ,
                FILE_FLAGS_AND_ATTRIBUTES(0),
            )
        }
        .map_err(io::Error::other)?;
        Ok(unsafe { std::fs::File::from_raw_handle(handle.0) })
    }

    pub fn reader(&self) -> io::Result<std::fs::File> {
        Self::reopen(&self.file.lock().unwrap())
    }
}

impl Encoded {
    pub fn memory(pixels: Pixels) -> io::Result<Self> {
        check_encoded_size(pixels.len() as u64)?;
        if !pixels.is_compact() {
            return Err(invalid("Animation input buffer is not compact"));
        }
        Ok(Self::Memory(pixels))
    }

    #[cfg(windows)]
    pub fn disk(file: std::fs::File) -> io::Result<Self> {
        let len = file.metadata()?.len();
        Ok(Self::Disk(std::sync::Arc::new(Disk {
            file: std::sync::Mutex::new(file),
            len,
        })))
    }

    pub fn len(&self) -> u64 {
        match self {
            Self::Memory(bytes) => bytes.len() as u64,
            #[cfg(windows)]
            Self::Disk(disk) => disk.len,
        }
    }

    pub fn is_disk(&self) -> bool {
        !matches!(self, Self::Memory(_))
    }

    pub fn read<const N: usize>(&self, offset: u64) -> io::Result<[u8; N]> {
        let mut bytes = [0; N];
        self.read_exact_at(offset, &mut bytes)?;
        Ok(bytes)
    }

    pub fn read_exact_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        let end = offset
            .checked_add(out.len() as u64)
            .filter(|&end| end <= self.len())
            .ok_or_else(|| invalid("Animation chunk outside encoded source"))?;
        match self {
            Self::Memory(bytes) => {
                out.copy_from_slice(&bytes[offset as usize..end as usize]);
                Ok(())
            }
            #[cfg(windows)]
            Self::Disk(disk) => {
                use std::io::{Seek, SeekFrom};
                let mut file = disk.file.lock().unwrap();
                file.seek(SeekFrom::Start(offset))?;
                file.read_exact(out)
            }
        }
    }
}

/// A capability obtained only from a successfully prepared animation, not an arbitrary path.
#[derive(Clone)]
pub struct Original(pub(crate) Encoded, pub(crate) AnimFormat);

impl Original {
    pub fn format(&self) -> AnimFormat {
        self.1
    }
    pub fn len(&self) -> u64 {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        false
    }
    pub fn is_disk_backed(&self) -> bool {
        self.0.is_disk()
    }
    pub fn write_to(&self, out: &mut impl Write, stop: &dyn Fn() -> bool) -> io::Result<[u8; 32]> {
        const CHUNK: usize = 64 * 1024;
        let mut digest = Sha256::new();
        #[cfg(windows)]
        let mut buffer = [0; CHUNK];
        let mut at = 0;
        while at < self.len() {
            check_cancel(stop)?;
            let n = (self.len() - at).min(CHUNK as u64) as usize;
            let chunk = match &self.0 {
                Encoded::Memory(bytes) => &bytes[at as usize..at as usize + n],
                #[cfg(windows)]
                Encoded::Disk(_) => {
                    self.0.read_exact_at(at, &mut buffer[..n])?;
                    &buffer[..n]
                }
            };
            out.write_all(chunk)?;
            digest.update(chunk);
            at += n as u64;
        }
        check_cancel(stop)?;
        Ok(digest.finalize().into())
    }
}
