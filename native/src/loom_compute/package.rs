//! Local-only receiver. The transport supplies bytes, never paths, keys or URLs.
//! Cache admission advances the version floor; only a healthy node changes recovery.
use crate::{install_file_leases, json_utf8};
use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Component, Path, PathBuf, Prefix},
    sync::Arc,
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_OPEN_REPARSE_POINT,
    },
};

mod manifest;
mod stage;
pub(super) use manifest::Manifest;
use stage::Stage;

type Result<T> = std::result::Result<T, &'static str>;
const CACHE: &str = "orch_cache_unavailable";
const ROLLBACK: &str = "orch_package_rollback";
const TRANSFER: &str = "orch_package_incomplete";
const DIGEST: &str = "orch_package_digest_invalid";

#[derive(Clone, PartialEq, Eq, Serialize)]
struct Index {
    floor: Manifest,
    good: Option<Manifest>,
}
otter_core::impl_json_object! {
    for Index (deny_unknown) {
        req "floor" => floor: Manifest,
        req "good" => good: Option<Manifest>,
    }
}

// Keep the read-only executable handle and its non-reparse ancestors pinned
// from digest verification through the probe and the entire managed process.
#[derive(Clone)]
pub(super) struct Package {
    pub(super) manifest: Manifest,
    path: PathBuf,
    _binary: Arc<File>,
    _directories: Arc<Vec<File>>,
}

impl Package {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

enum Pending {
    Cached(Package),
    Receiving(Manifest, Stage),
}

pub(super) struct Store {
    root: PathBuf,
    key: [u8; 32],
    index: Option<Index>,
    pending: Option<Pending>,
    _lock: File,
    directories: Arc<Vec<File>>,
}

impl Store {
    /// `profile` and `public_key_b64` are trusted local configuration only.
    pub(super) fn open(profile: &Path, public_key_b64: &str) -> Result<Self> {
        let key = manifest::publisher(public_key_b64)?;
        if !matches!(profile.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(b'C')))
        {
            return Err(CACHE);
        }
        let _profile = install_file_leases::shared_directories(profile).map_err(|_| CACHE)?;
        let root = profile.join("orch-compute");
        match fs::create_dir(&root) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(CACHE),
            _ => {}
        }
        let directories = install_file_leases::shared_directories(&root).map_err(|_| CACHE)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(root.join(".lock"))
            .map_err(|_| CACHE)?;
        crate::art_source_cache::regular(&lock).map_err(|_| CACHE)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        unsafe { GetFileInformationByHandle(HANDLE(lock.as_raw_handle()), &mut info) }
            .map_err(|_| CACHE)?;
        if info.nNumberOfLinks != 1 {
            return Err(CACHE);
        }
        let index = read_index(&root)?;
        if let Some(saved) = &index {
            saved.floor.verify(&key)?;
            if let Some(good) = &saved.good {
                good.verify(&key)?;
                saved.floor.require_at_least(good)?;
            }
        }
        Ok(Self {
            root,
            key,
            index,
            pending: None,
            _lock: lock,
            directories: Arc::new(directories),
        })
    }

    /// A new offer always discards any incomplete transfer. Only verified cache
    /// hits can skip the bytes. Failed chunks cannot leave a finishable prefix.
    pub(super) fn begin(&mut self, manifest: &Manifest) -> Result<u64> {
        self.pending = None;
        manifest.verify(&self.key)?;
        if let Some(saved) = &self.index {
            manifest.require_at_least(&saved.floor)?;
        }
        if let Some(cached) = self.cached(manifest)? {
            self.pending = Some(Pending::Cached(cached));
            return Ok(manifest.size);
        }
        if fs::read_dir(&self.root)
            .map_err(|_| CACHE)?
            .take(64)
            .count()
            >= 64
        {
            return Err("orch_cache_full");
        }
        self.pending = Some(Pending::Receiving(
            manifest.clone(),
            Stage::new(&self.root)?,
        ));
        Ok(0)
    }

    pub(super) fn append(&mut self, offset: u64, bytes: &[u8]) -> Result<u64> {
        let Some(Pending::Receiving(manifest, mut stage)) = self.pending.take() else {
            return Err(TRANSFER);
        };
        let next = stage.append(offset, bytes, manifest.size)?;
        self.pending = Some(Pending::Receiving(manifest, stage));
        Ok(next)
    }

    pub(super) fn finish(&mut self) -> Result<Package> {
        let package = match self.pending.take().ok_or(TRANSFER)? {
            Pending::Cached(package) => package,
            Pending::Receiving(manifest, stage) => {
                stage.publish(&manifest, &self.path(&manifest))?;
                self.cached(&manifest)?.ok_or(CACHE)?
            }
        };
        self.save(Index {
            floor: package.manifest.clone(),
            good: self.index.as_ref().and_then(|i| i.good.clone()),
        })?;
        Ok(package)
    }

    /// Only the current candidate may become healthy. A recovered package is
    /// already known-good and must never lower the persisted transfer floor.
    pub(super) fn mark_good(&mut self, package: &Package) -> Result<()> {
        let current = self.index.as_ref().ok_or(CACHE)?;
        if package.path != self.path(&package.manifest) {
            return Err(CACHE);
        }
        if current.good.as_ref() == Some(&package.manifest) {
            return Ok(());
        }
        if current.floor != package.manifest {
            return Err(ROLLBACK);
        }
        self.save(Index {
            floor: current.floor.clone(),
            good: Some(package.manifest.clone()),
        })
    }

    pub(super) fn recover(&self) -> Result<Option<Package>> {
        match self.index.as_ref().and_then(|i| i.good.as_ref()) {
            Some(good) => self.cached(good),
            None => Ok(None),
        }
    }

    fn path(&self, manifest: &Manifest) -> PathBuf {
        self.root.join(format!("{}.exe", manifest.sha256))
    }

    fn cached(&self, manifest: &Manifest) -> Result<Option<Package>> {
        let path = self.path(manifest);
        let file = match install_file_leases::binary(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(CACHE),
        };
        manifest.verify_binary(&file)?;
        Ok(Some(Package {
            manifest: manifest.clone(),
            path,
            _binary: Arc::new(file),
            _directories: self.directories.clone(),
        }))
    }

    fn save(&mut self, index: Index) -> Result<()> {
        if read_index(&self.root)? != self.index {
            return Err(CACHE);
        }
        if self.index.as_ref() != Some(&index) {
            let bytes = json_utf8::to_vec(&index).map_err(|_| CACHE)?;
            crate::art_source_cache_file::write(&self.root.join("installed.json"), &bytes, &|| {
                false
            })
            .map_err(|_| CACHE)?;
            self.index = Some(index);
        }
        Ok(())
    }
}

fn read_index(dir: &Path) -> Result<Option<Index>> {
    let file = match install_file_leases::binary(&dir.join("installed.json")) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(CACHE),
    };
    let mut bytes = Vec::new();
    if file.take(4097).read_to_end(&mut bytes).map_err(|_| CACHE)? > 4096 {
        return Err(CACHE);
    }
    json_utf8::from_slice(&bytes).map(Some).map_err(|_| CACHE)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
mod tests;
