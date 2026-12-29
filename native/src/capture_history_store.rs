//! Independent-profile history storage; corrupt sources stop writes, while full-byte baselines/original recovery transactions protect competing writers.
use super::{Data, MAX_BYTES};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
};

pub(crate) struct Store {
    root: PathBuf,
    path: PathBuf,
    expected: Option<crate::pixels::Pixels>,
    _lease: File,
    _directories: Vec<File>,
}
pub(crate) struct Flushed {
    pub originals: Vec<std::sync::Arc<()>>,
    pub vectors: Vec<std::sync::Arc<()>>,
}

impl Store {
    pub fn root(&self) -> &Path {
        &self.root
    }
    /// Read only the caller-selected native profile; do not automatically probe other profiles.
    pub fn open(root: &Path) -> Result<(Self, Data), String> {
        let directories = crate::profile_directory::pin(root).map_err(|e| e.to_string())?;
        let lease = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(root.join("history.lock"))
            .map_err(|e| e.to_string())?;
        regular(&lease).map_err(|e| e.to_string())?;
        let path = root.join("history.json");
        let expected = read(&path).map_err(|e| e.to_string())?;
        let data = match &expected {
            Some(bytes) => Data::decode(bytes)?,
            None => Data::default(),
        };
        Ok((
            Self {
                root: root.to_path_buf(),
                path,
                expected,
                _lease: lease,
                _directories: directories,
            },
            data,
        ))
    }
    pub fn save(&mut self, data: &Data) -> Result<Flushed, String> {
        // Root extensions and up to LIMIT bounded entries remain within MAX_BYTES.
        let bytes = otter_core::json_utf8::to_vec(data).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_BYTES {
            return Err("History output exceeds 24 MiB; original preserved".into());
        }
        let lease =
            crate::pixels::reserve(bytes.capacity()).ok_or("History storage budget exhausted")?;
        let bytes = crate::pixels::Pixels::from_reserved(bytes, lease);
        let mut flushed = Flushed {
            originals: Vec::new(),
            vectors: Vec::new(),
        };
        for entry in &data.screenshots {
            if let Some(png) = &entry.pending_original {
                let digest = entry
                    .original_digest
                    .as_deref()
                    .ok_or("Missing history original digest")?;
                super::originals::write(&self.root, digest, png)?;
                flushed.originals.push(entry.key.clone());
            }
            if let Some(vec_bytes) = &entry.pending_vectors {
                let digest = entry
                    .vector_digest
                    .as_deref()
                    .ok_or("Missing history vector digest")?;
                super::vectors::write(&self.root, digest, vec_bytes)?;
                flushed.vectors.push(entry.key.clone());
            }
        }
        let cancel = AtomicBool::new(false);
        if let Some(expected) = &self.expected {
            let published = crate::session_file_replace::Replacement::prepare_bytes(
                &self.path,
                expected,
                bytes.clone(),
                &cancel,
            )
            .map_err(|e| e.to_string())?
            .commit(&cancel)
            .map_err(|e| format!("History publication failed: {e:?}"))?;
            self.expected = Some(bytes);
            if published.retained_recovery.is_some() {
                // Publication succeeded. Release pending pixels and let the next
                // revision use the new baseline; skip pruning on this write.
                eprintln!("native-capture-history: saved; previous recovery file retained");
                return Ok(flushed);
            }
        } else {
            crate::session_file_write::Staged::prepare_bytes(&self.path, bytes.clone(), &cancel)
                .map_err(|e| e.to_string())?
                .commit_new(&cancel)
                .map_err(|e| e.to_string())?;
            self.expected = Some(bytes);
        }
        super::originals::prune(&self.root, &data.screenshots);
        super::vectors::prune(&self.root, &data.screenshots);
        Ok(flushed)
    }
}
fn regular(file: &File) -> io::Result<u64> {
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "History requires regular non-reparse files",
        ));
    }
    Ok(metadata.len())
}
fn read(path: &Path) -> io::Result<Option<crate::pixels::Pixels>> {
    let mut file = match OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let size = regular(&file)?;
    if size > MAX_BYTES as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "History exceeds 24 MiB",
        ));
    }
    let lease = crate::pixels::reserve(size as usize)
        .ok_or_else(|| io::Error::other("History read budget exhausted"))?;
    let mut bytes = vec![0; size as usize];
    file.read_exact(&mut bytes)?;
    Ok(Some(crate::pixels::Pixels::from_reserved(bytes, lease)))
}

#[cfg(test)]
pub(crate) mod fixture {
    use std::path::{Path, PathBuf};

    pub(crate) struct Root(PathBuf);
    impl Root {
        pub(crate) fn new() -> Self {
            let id = unsafe { windows::Win32::System::Com::CoCreateGuid().unwrap() };
            let path = std::env::temp_dir().join(format!("otter-capture-history-{id:?}"));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Root {
        fn drop(&mut self) {
            // Only retire expected files in the directory created by this fixture.
            // Unexpected recovery files remain available for diagnosis.
            let images = crate::capture_history::originals::dir(&self.0);
            if let Ok(entries) = std::fs::read_dir(&images) {
                for entry in entries.flatten() {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
            let _ = std::fs::remove_dir(&images);
            for name in ["history.json", "history.lock"] {
                let _ = std::fs::remove_file(self.0.join(name));
            }
            let _ = std::fs::remove_dir(&self.0);
        }
    }
}
