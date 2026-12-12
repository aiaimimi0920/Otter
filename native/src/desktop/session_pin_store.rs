//! Layer resources are immutable PBGRA files. Only an explicit session location
//! grants access to the fixed adjacent store; JSON supplies no filesystem paths.
use super::{final_path, valid_name, Root};
use crate::{pixels::Pixels, session_file_write::Staged};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};
#[path = "session_pin_codec.rs"]
mod codec;
pub(in crate::desktop) use codec::{Batch, Reader};

const DIRECTORY: &str = ".otter-pin-layers";
const MAX_FILES: usize = 16_384;
const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const LIMIT: &str =
    "Pin layer store limit reached (2 GiB or 16384 files). Save to another directory.";

struct Store {
    root: Root,
    _parent: Root,
}

impl Store {
    fn open(session: &Path, write: bool) -> io::Result<Self> {
        let parent = session
            .parent()
            .filter(|path| path.is_absolute())
            .ok_or_else(|| invalid("Layer storage requires an absolute session path"))?;
        let parent = Root::open(parent).map_err(io::Error::other)?;
        let path = parent.resolved.join(DIRECTORY);
        if write {
            match fs::create_dir(&path) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                other => other?,
            }
        }
        // Do not follow a junction/symlink substituted for the fixed sibling.
        let directory = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_WRITE.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(&path)?;
        let metadata = directory.metadata()?;
        if !metadata.is_dir()
            || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
            || final_path(&directory).map_err(io::Error::other)? != path
        {
            return Err(invalid("Invalid pin layer store"));
        }
        let root = Root {
            _directory: directory,
            requested: path
                .to_str()
                .ok_or_else(|| invalid("Invalid pin store path"))?
                .trim_start_matches(r"\\?\")
                .to_owned(),
            resolved: path,
        };
        Ok(Self {
            root,
            _parent: parent,
        })
    }

    fn resource(&self, key: &str) -> PathBuf {
        let name = format!("{key}.pbgra");
        debug_assert!(valid_name(&name));
        self.root.resolved.join(name)
    }

    fn read(&self, key: &str) -> io::Result<File> {
        let path = self.resource(key);
        self.root
            .open_image(
                path.to_str()
                    .ok_or_else(|| invalid("Invalid pin resource path"))?,
            )
            .map_err(io::Error::other)
    }

    fn exists(&self, key: &str) -> io::Result<bool> {
        match fs::symlink_metadata(self.resource(key)) {
            Ok(meta)
                if meta.is_file()
                    && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 =>
            {
                Ok(true)
            }
            Ok(_) => Err(invalid("Invalid pin layer resource")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn writer(&self) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(self.root.resolved.join("writer.lock"))?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(invalid("Invalid pin layer store lock"));
        }
        Ok(file)
    }

    /// Never prune other sessions' assets. Count previous generations and any
    /// crash leftovers, then preflight all new content under a single writer.
    fn admit(&self, resources: &HashMap<String, Pixels>, cancel: &AtomicBool) -> io::Result<()> {
        let (mut count, mut total) = (0usize, 0u64);
        for item in fs::read_dir(&self.root.resolved)? {
            check(cancel)?;
            let item = item?;
            if item.file_name() == "writer.lock" {
                continue;
            }
            let metadata = item.metadata()?;
            if !metadata.is_file()
                || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
            {
                return Err(invalid("Unexpected entry in pin layer store"));
            }
            count += 1;
            total = total.saturating_add(metadata.len());
            if count > MAX_FILES || total > MAX_BYTES {
                return Err(invalid(LIMIT));
            }
        }
        for (key, pixels) in resources {
            check(cancel)?;
            if !self.exists(key)? {
                count += 1;
                total = total.saturating_add(pixels.len() as u64);
                if count > MAX_FILES || total > MAX_BYTES {
                    return Err(invalid(LIMIT));
                }
            }
        }
        Ok(())
    }
}

pub(in crate::desktop) struct Guards {
    _files: Vec<File>,
    _store: Store,
}

impl Batch {
    pub(in crate::desktop) fn publish(
        self,
        session: &Path,
        cancel: &AtomicBool,
    ) -> io::Result<Option<Guards>> {
        if self.is_empty() {
            return Ok(None);
        }
        check(cancel)?;
        let store = Store::open(session, true)?;
        let _lock = store.writer()?;
        store.admit(&self.resources, cancel)?;
        let mut files = Vec::with_capacity(self.resources.len());
        for (key, pixels) in self.resources {
            check(cancel)?;
            let path = store.resource(&key);
            if !store.exists(&key)? {
                Staged::prepare_bytes(&path, pixels.clone(), cancel)?.commit_new(cancel)?;
            }
            // A same-name file is not proof of content. Reopen, compare exactly
            // and keep the no-write/no-delete handle through manifest commit.
            let mut file = store.read(&key)?;
            if file.metadata()?.len() != pixels.len() as u64 {
                return Err(invalid("Pin layer resource length mismatch"));
            }
            let mut chunk = [0; 65536];
            for expected in pixels.chunks(chunk.len()) {
                check(cancel)?;
                file.read_exact(&mut chunk[..expected.len()])?;
                if &chunk[..expected.len()] != expected {
                    return Err(invalid(
                        "Damaged pin layer resource; save to another directory",
                    ));
                }
            }
            files.push(file);
        }
        check(cancel)?;
        Ok(Some(Guards {
            _files: files,
            _store: store,
        }))
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn check(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Pin layer operation cancelled",
        ))
    } else {
        Ok(())
    }
}
