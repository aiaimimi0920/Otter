//! Local consent is separate from pairing, cannot change Loom or device, and never travels over the wire.
use crate::install_file_leases::{binary, shared_directories};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    os::windows::{fs::MetadataExt, io::AsRawHandle},
    path::{Component, Path, PathBuf, Prefix},
    sync::{atomic::AtomicBool, Arc},
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT,
};

const FILE: &str = "loom-compute.json";
const LIMIT: usize = 64 * 1024;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "tests/disposable.rs"]
pub(super) mod disposable;

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Scope {
    pub(crate) origin: String,
    pub(crate) loom_id: String,
    pub(crate) device_id: String,
}
otter_core::impl_json_object! {
    for Scope (deny_unknown) {
        req "origin" => origin: String,
        req "loomId" => loom_id: String,
        req "deviceId" => device_id: String,
    }
}

pub(crate) enum Choice {
    Projects(PathBuf),
    Herdr {
        projects: PathBuf,
        config: Option<PathBuf>,
    },
    Revoke,
}

impl Choice {
    pub(crate) fn revokes(&self) -> bool {
        matches!(self, Self::Revoke | Self::Herdr { config: None, .. })
    }
}

/// Keep the chosen directory and optional read-only config pinned for the entire execution lifetime.
#[derive(Clone)]
pub(crate) struct Grant {
    pub(crate) projects_root: PathBuf,
    pub(crate) herdr_config: Option<PathBuf>,
    pub(crate) herdr_sha256: Option<String>,
    _pins: Arc<Vec<File>>,
}

impl Grant {
    pub(crate) fn validate(&self) -> io::Result<()> {
        let mut project = false;
        for (i, entry) in fs::read_dir(&self.projects_root)?.enumerate() {
            let meta = entry?.metadata()?;
            if i >= 4096 || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                return Err(invalid());
            }
            project |= meta.is_dir();
        }
        if !project
            || self
                .herdr_config
                .as_deref()
                .map(config_digest)
                .transpose()?
                != self.herdr_sha256
        {
            return Err(invalid());
        }
        Ok(())
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Invalid local Loom compute consent",
    )
}

fn local(path: &Path) -> io::Result<()> {
    if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(b'C')))
        || !path.is_absolute()
    {
        return Err(invalid());
    }
    Ok(())
}

fn limited(file: File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT || bytes.is_empty() {
        return Err(invalid());
    }
    Ok(bytes)
}

fn config_digest(path: &Path) -> io::Result<String> {
    let bytes = limited(binary(path)?)?;
    std::str::from_utf8(&bytes).map_err(|_| invalid())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn id(file: &File) -> io::Result<String> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }?;
    Ok(format!(
        "{:08x}{:08x}{:08x}",
        info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
    ))
}

fn open(profile: &Path, projects: PathBuf, config: Option<PathBuf>) -> io::Result<(Grant, String)> {
    local(&projects)?;
    let mut pins = shared_directories(&projects)?;
    let folder = id(pins.last().ok_or_else(invalid)?)?;
    let root = projects.canonicalize()?;
    let control = profile.canonicalize()?;
    if root.starts_with(&control) || control.starts_with(&root) {
        return Err(invalid());
    }
    if let Some(path) = &config {
        local(path)?;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(invalid)?;
        if name.contains(':')
            || name.chars().any(char::is_control)
            || !name.to_ascii_lowercase().ends_with(".toml")
        {
            return Err(invalid());
        }
        pins.extend(shared_directories(path.parent().ok_or_else(invalid)?)?);
        pins.push(binary(path)?);
        let real = path.canonicalize()?;
        if real.starts_with(&root) || real.starts_with(&control) {
            return Err(invalid());
        }
    }
    let grant = Grant {
        projects_root: projects,
        herdr_sha256: config.as_deref().map(config_digest).transpose()?,
        herdr_config: config,
        _pins: Arc::new(pins),
    };
    grant.validate()?;
    Ok((grant, folder))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    scope: Scope,
    projects: PathBuf,
    folder: String,
    config: Option<PathBuf>,
    digest: Option<String>,
}
otter_core::impl_json_object! {
    for Record (deny_unknown) {
        req "scope" => scope: Scope,
        req "projects" => projects: PathBuf,
        req "folder" => folder: String,
        req "config" => config: Option<PathBuf>,
        req "digest" => digest: Option<String>,
    }
}

// Bind the local approval to this Windows user and profile; a copied or edited JSON file is not consent.
fn seal(profile: &Path, record: &Record) -> io::Result<[u8; 32]> {
    let data = crate::json_utf8::to_vec(&("otter.loom-compute.v1", profile, record))?;
    Ok(Sha256::digest(data).into())
}

fn read(profile: &Path, bytes: Option<&[u8]>) -> io::Result<Option<Record>> {
    let Some(bytes) = bytes else { return Ok(None) };
    let Some((record, proof)) = crate::json_utf8::from_slice::<Option<(Record, String)>>(bytes)?
    else {
        return Ok(None);
    };
    if *crate::device_key_protection::unprotect(&proof).map_err(|_| invalid())?
        != seal(profile, &record)?
    {
        return Err(invalid());
    }
    Ok(Some(record))
}

fn publish(
    path: &Path,
    before: Option<&[u8]>,
    bytes: Vec<u8>,
    cancel: &AtomicBool,
) -> io::Result<()> {
    if bytes.len() > LIMIT {
        return Err(invalid());
    }
    let lease = crate::pixels::reserve(bytes.capacity()).ok_or_else(invalid)?;
    let next = crate::pixels::Pixels::from_reserved(bytes, lease);
    if let Some(before) = before {
        let saved =
            crate::session_file_replace::Replacement::prepare_bytes(path, before, next, cancel)?
                .commit(cancel)
                .map_err(|e| e.error)?;
        if let Some((_, error)) = saved.retained_recovery {
            return Err(error);
        }
    } else {
        crate::session_file_write::Staged::prepare_bytes(path, next, cancel)?.commit_new(cancel)?;
    }
    Ok(())
}

/// Run on a bounded background worker. An expired config can always be removed without opening it.
pub(crate) fn apply(
    profile: &Path,
    scope: &Scope,
    choice: Option<Choice>,
    cancel: &AtomicBool,
) -> io::Result<Option<Grant>> {
    local(profile)?;
    if crate::device_session_attempt::canonical_origin(&scope.origin).as_ref() != Ok(&scope.origin)
        || !crate::projection_delivery::share::loom_id(&scope.loom_id)
        || !crate::device_identity::valid_field(&scope.device_id, 160)
    {
        return Err(invalid());
    }
    let _pins = shared_directories(profile)?;
    let path = profile.join(FILE);
    let before = match binary(&path) {
        Ok(file) => Some(limited(file)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let previous = || read(profile, before.as_deref());
    let (grant, folder) = match choice {
        None => {
            let Some(old) = previous()?.filter(|old| old.scope == *scope) else {
                return Ok(None);
            };
            let (grant, folder) = open(profile, old.projects, old.config)?;
            if old.folder != folder || grant.herdr_sha256 != old.digest {
                return Err(invalid());
            }
            return Ok(Some(grant));
        }
        Some(Choice::Revoke) => {
            if matches!(previous(), Ok(Some(old)) if old.scope != *scope) {
                return Err(invalid());
            }
            if before.is_some() {
                publish(&path, before.as_deref(), b"null".to_vec(), cancel)?;
            }
            return Ok(None);
        }
        Some(Choice::Projects(projects)) => open(profile, projects, None)?,
        Some(Choice::Herdr { projects, config }) => {
            let old = previous()?
                .filter(|old| old.scope == *scope && old.projects == projects)
                .ok_or_else(invalid)?;
            let (grant, folder) = open(profile, projects, config)?;
            if old.folder != folder {
                return Err(invalid());
            }
            (grant, folder)
        }
    };
    let record = Record {
        scope: scope.clone(),
        projects: grant.projects_root.clone(),
        folder,
        config: grant.herdr_config.clone(),
        digest: grant.herdr_sha256.clone(),
    };
    let proof =
        crate::device_key_protection::protect(&seal(profile, &record)?).map_err(|_| invalid())?;
    let bytes = crate::json_utf8::to_vec(&(record, proof))?;
    publish(&path, before.as_deref(), bytes, cancel)?;
    Ok(Some(grant))
}
