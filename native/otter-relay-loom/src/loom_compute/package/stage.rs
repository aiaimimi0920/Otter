//! Own only a freshly created file. Neither publication nor failure cleanup
//! ever reopens its temporary name or replaces a prior executable.
use super::{File, Manifest, OpenOptions, OpenOptionsExt, Path, Result, CACHE, DIGEST, TRANSFER};
use crate::session_file_rename::{rename_new, retire};
use sha2::{Digest, Sha256};
use std::io::Write;
use windows::Win32::{
    Foundation::GENERIC_WRITE,
    Storage::FileSystem::{DELETE, FILE_FLAG_OPEN_REPARSE_POINT},
    System::Com::CoCreateGuid,
};

pub(super) struct Stage {
    file: File,
    received: u64,
    hash: Sha256,
    published: bool,
}

impl Stage {
    pub(super) fn new(root: &Path) -> Result<Self> {
        let id = unsafe { CoCreateGuid() }.map_err(|_| CACHE)?;
        let file = OpenOptions::new()
            .write(true)
            .access_mode(GENERIC_WRITE.0 | DELETE.0)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(root.join(format!(".receive-{id:?}.part")))
            .map_err(|_| CACHE)?;
        Ok(Self {
            file,
            received: 0,
            hash: Sha256::new(),
            published: false,
        })
    }

    pub(super) fn append(&mut self, offset: u64, bytes: &[u8], size: u64) -> Result<u64> {
        if offset != self.received || bytes.is_empty() || bytes.len() as u64 > size - self.received
        {
            return Err(TRANSFER);
        }
        self.file.write_all(bytes).map_err(|_| CACHE)?;
        self.hash.update(bytes);
        self.received += bytes.len() as u64;
        Ok(self.received)
    }

    pub(super) fn publish(mut self, manifest: &Manifest, target: &Path) -> Result<()> {
        if self.received != manifest.size {
            return Err(TRANSFER);
        }
        if format!("{:x}", self.hash.finalize_reset()) != manifest.sha256 {
            return Err(DIGEST);
        }
        self.file.sync_all().map_err(|_| CACHE)?;
        rename_new(&self.file, target).map_err(|_| CACHE)?;
        self.published = true;
        Ok(())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.published {
            let _ = retire(&self.file);
        }
    }
}
