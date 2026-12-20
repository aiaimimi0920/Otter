//! Native clipboard PNG staging/publication; cancellable before publication, persistent afterward, independent of window destruction.
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
};
/// Hash-read limit for one cleanup pass; cache_policy determines disk quota.
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 4096;
#[path = "clipboard_cache_animation.rs"]
mod animation;
#[path = "clipboard_cache_cleanup.rs"]
mod cleanup;
pub(crate) use animation::stage as stage_animation;
#[path = "clipboard_cache_eviction.rs"]
mod eviction;
#[path = "clipboard_cache_hdr.rs"]
mod hdr;
#[path = "clipboard_cache_receipt.rs"]
mod receipt;
pub use hdr::stage as stage_hdr;
pub struct PreparedBatch {
    entries: Vec<(crate::session_file_write::Staged, String, receipt::Draft)>,
    _lock: File,
}
impl PreparedBatch {
    /// Commit every staged PNG in selection order while retaining the shared cache lock until Shell finishes.
    pub(crate) fn commit_drag(self, cancel: &AtomicBool) -> io::Result<(Vec<PathBuf>, File)> {
        let lock = self._lock.try_clone()?;
        let mut paths = Vec::with_capacity(self.entries.len());
        for (staged, stem, receipt) in self.entries {
            let path = staged.commit_incremented(&stem, Some("png"), cancel)?;
            let file = receipt::open_published(&path).map_err(|error| {
                io::Error::other(format!(
                    "Clipboard PNG retained at {}; ownership receipt failed: {error}",
                    path.display()
                ))
            })?;
            receipt.publish(&path, &file).map_err(|error| {
                io::Error::other(format!(
                    "Clipboard PNG retained at {}; ownership receipt failed: {error}",
                    path.display()
                ))
            })?;
            paths.push(ordinary_path(path)?);
        }
        Ok((paths, lock))
    }
}
pub struct Prepared {
    staged: crate::session_file_write::Staged,
    stem: String,
    extension: &'static str,
    receipt: receipt::Draft,
    // The exclusive file handle spans admission, staging, and publication; processes cannot simultaneously consume the same remaining capacity.
    _lock: File,
}
impl Prepared {
    /// Drag-out delivers only a newly generated copy; hold the cache lock until Shell finishes so it can move that copy, not the user's original.
    pub(crate) fn commit_drag(self, cancel: &AtomicBool) -> io::Result<(PathBuf, File)> {
        let lock = self._lock.try_clone()?;
        let path = self.commit(cancel)?;
        Ok((path, lock))
    }
    /// Callers must check request owner/document/cancellation on the main thread; afterward retain the file even if clipboard publication partially fails.
    pub fn commit(self, cancel: &AtomicBool) -> io::Result<PathBuf> {
        self.publish(cancel, false).map(|(path, _)| path)
    }
    /// The document original obtains a read-only lease before the cache lock releases; deny write/delete sharing for the lease lifetime.
    pub(crate) fn commit_leased(self, cancel: &AtomicBool) -> io::Result<(PathBuf, File)> {
        let (path, lease) = self.publish(cancel, true)?;
        Ok((
            path,
            lease.ok_or_else(|| io::Error::other("Missing original file lease"))?,
        ))
    }
    fn publish(self, cancel: &AtomicBool, leased: bool) -> io::Result<(PathBuf, Option<File>)> {
        let path = self
            .staged
            .commit_incremented(&self.stem, Some(self.extension), cancel)?;
        let file = receipt::open_published(&path).map_err(|error| {
            let step = if leased {
                "original lease"
            } else {
                "ownership receipt"
            };
            io::Error::other(format!(
                "Clipboard PNG retained at {}; {step} failed: {error}",
                path.display()
            ))
        })?;
        // Receipt verification and the long-lived lease share one read-only handle; post-publication failure still retains the PNG.
        self.receipt.publish(&path, &file).map_err(|error| {
            io::Error::other(format!(
                "Clipboard PNG retained at {}; ownership receipt failed: {error}",
                path.display()
            ))
        })?;
        Ok((ordinary_path(path)?, leased.then_some(file)))
    }
}

// canonicalize produces verbatim prefixes; convert only known disk/UNC forms without widening device-namespace admission.
fn ordinary_path(path: PathBuf) -> io::Result<PathBuf> {
    use std::{
        ffi::OsString,
        os::windows::ffi::{OsStrExt, OsStringExt},
        path::{Component, Prefix},
    };
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Missing cache filesystem prefix",
        ));
    };
    let units: Vec<_> = path.as_os_str().encode_wide().collect();
    match prefix.kind() {
        Prefix::VerbatimDisk(_) => Ok(PathBuf::from(OsString::from_wide(&units[4..]))),
        Prefix::VerbatimUNC(_, _) => {
            let mut ordinary = vec![b'\\' as u16; 2];
            ordinary.extend_from_slice(&units[8..]);
            Ok(PathBuf::from(OsString::from_wide(&ordinary)))
        }
        Prefix::Disk(_) | Prefix::UNC(_, _) => Ok(path),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unsupported cache filesystem prefix",
        )),
    }
}

pub fn stage(
    profile: &Path,
    stem: &str,
    png: crate::pixels::Pixels,
    cancel: &AtomicBool,
) -> io::Result<Prepared> {
    stage_with_policy(profile, stem, png, cancel, Default::default())
}
pub fn stage_with_policy(
    profile: &Path,
    stem: &str,
    png: crate::pixels::Pixels,
    cancel: &AtomicBool,
    policy: crate::cache_policy::Policy,
) -> io::Result<Prepared> {
    check(cancel)?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid clipboard PNG signature",
        ));
    }
    stage_encoded(profile, stem, png, "png", cancel, policy)
}

fn stage_encoded(
    profile: &Path,
    stem: &str,
    bytes: crate::pixels::Pixels,
    extension: &'static str,
    cancel: &AtomicBool,
    policy: crate::cache_policy::Policy,
) -> io::Result<Prepared> {
    let (directory, lock) = admit_staging(profile, stem, bytes.len() as u64, cancel, policy)?;
    let receipt = receipt::Draft::new(&bytes)?;
    let staged = crate::session_file_write::Staged::prepare_bytes(
        &directory.join(format!("pending.{extension}")),
        bytes,
        cancel,
    )?;
    Ok(Prepared {
        staged,
        stem: stem.into(),
        extension,
        receipt,
        _lock: lock,
    })
}
pub fn stage_batch_with_policy(
    profile: &Path,
    items: Vec<(String, crate::pixels::Pixels)>,
    cancel: &AtomicBool,
    policy: crate::cache_policy::Policy,
) -> io::Result<PreparedBatch> {
    check(cancel)?;
    if items.is_empty() || items.len() > 32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid clipboard batch size",
        ));
    }
    let mut total_incoming = 0u64;
    for (stem, png) in &items {
        if stem.len() > crate::file_naming::MAX_CONTEXT_BYTES
            || png.len() as u64 > 257 * 1024 * 1024
            || !png.starts_with(b"\x89PNG\r\n\x1a\n")
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid clipboard PNG input",
            ));
        }
        let item_total = (png.len() as u64)
            .checked_add(receipt::MAX_BYTES as u64)
            .ok_or_else(full)?;
        total_incoming = total_incoming.checked_add(item_total).ok_or_else(full)?;
    }
    let (directory, lock) = admit_staging_total(profile, total_incoming, cancel, policy)?;
    let mut entries = Vec::with_capacity(items.len());
    for (index, (stem, png)) in items.into_iter().enumerate() {
        check(cancel)?;
        let receipt = receipt::Draft::new(&png)?;
        let staged = crate::session_file_write::Staged::prepare_bytes(
            &directory.join(format!("pending-{index}.png")),
            png,
            cancel,
        )?;
        entries.push((staged, stem, receipt));
    }
    Ok(PreparedBatch {
        entries,
        _lock: lock,
    })
}
fn admit_staging(
    profile: &Path,
    stem: &str,
    incoming: u64,
    cancel: &AtomicBool,
    policy: crate::cache_policy::Policy,
) -> io::Result<(PathBuf, File)> {
    if stem.len() > crate::file_naming::MAX_CONTEXT_BYTES || incoming > 257 * 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid clipboard cache input",
        ));
    }
    admit_staging_total(
        profile,
        incoming + receipt::MAX_BYTES as u64,
        cancel,
        policy,
    )
}
fn admit_staging_total(
    profile: &Path,
    incoming_total: u64,
    cancel: &AtomicBool,
    policy: crate::cache_policy::Policy,
) -> io::Result<(PathBuf, File)> {
    let policy = policy
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    check(cancel)?;
    if !profile.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid clipboard cache input",
        ));
    }
    // Validate only the owning PNG encoder's container here; do not treat arbitrary external input as a fully decoded PNG.
    if policy.temp_cache_max_bytes != 0 && incoming_total > policy.temp_cache_max_bytes {
        return Err(full());
    }
    let directory = profile.join("clipboard_cache");
    for path in [profile, directory.as_path()] {
        crate::profile_directory::validate(path)?;
    }
    fs::create_dir_all(&directory)?;
    for path in [profile, directory.as_path()] {
        crate::profile_directory::validate(path)?;
    }
    let lock = acquire_lock(&directory.join("cache.lock"), cancel)?;
    eviction::admit_staging(&directory, incoming_total, policy, cancel)?;
    Ok((directory, lock))
}
fn full() -> io::Error {
    io::Error::other("Clipboard cache capacity exhausted; files retained")
}
fn acquire_lock(path: &Path, cancel: &AtomicBool) -> io::Result<File> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    loop {
        check(cancel)?;
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(path)
        {
            Ok(file) => {
                let metadata = file.metadata()?;
                if !metadata.is_file()
                    || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Invalid clipboard cache lock",
                    ));
                }
                return Ok(file);
            }
            Err(error)
                if matches!(error.raw_os_error(), Some(32 | 33))
                    && std::time::Instant::now() < deadline =>
            {
                // Wait briefly only during background lock contention, allowing UI to reclaim cancelled results; no idle polling.
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => return Err(error),
        }
    }
}
fn check(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Clipboard cache cancelled",
        ))
    } else {
        Ok(())
    }
}

/// Measure regular non-lock payload files in `<profile>/clipboard_cache` without mutating disk.
pub fn inspect_usage(profile: &Path) -> (u64, usize) {
    let directory = profile.join("clipboard_cache");
    if crate::profile_directory::validate(profile).is_err()
        || crate::profile_directory::validate(&directory).is_err()
    {
        return (0, 0);
    }
    let Ok(entries) = fs::read_dir(&directory) else {
        return (0, 0);
    };
    let (mut bytes, mut count) = (0u64, 0usize);
    for entry in entries.take(MAX_ENTRIES.saturating_mul(2)).flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == "cache.lock" || name_str.starts_with(".otter-clipboard-") {
            continue;
        }
        if let Ok(meta) = fs::symlink_metadata(entry.path()) {
            if meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
                bytes = bytes.saturating_add(meta.len());
                count += 1;
            }
        }
    }
    (bytes, count)
}

/// Safely retire all unleased clipboard cache records under `cache.lock`; active leases stay intact.
pub fn clear_unlocked(profile: &Path, cancel: &AtomicBool) -> io::Result<(usize, u64)> {
    check(cancel)?;
    let directory = profile.join("clipboard_cache");
    crate::profile_directory::validate(profile)?;
    if !directory.try_exists()? {
        return Ok((0, 0));
    }
    crate::profile_directory::validate(&directory)?;
    let _lock = acquire_lock(&directory.join("cache.lock"), cancel)?;
    let mut removed = 0usize;
    let mut freed = 0u64;
    let mut read_bytes = 0u64;
    for entry in fs::read_dir(&directory)?.take(MAX_ENTRIES.saturating_mul(2)) {
        check(cancel)?;
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_prefix(".otter-clipboard-"))
            .and_then(|s| s.strip_suffix(".json"))
        else {
            continue;
        };
        if id.len() != 36 || uuid::Uuid::parse_str(id).is_err() {
            continue;
        }
        match cleanup::retire_matching(&directory, &entry.path(), |_| true, &mut read_bytes, cancel)
        {
            Ok(Some(bytes)) => {
                removed += 1;
                freed = freed.saturating_add(bytes);
            }
            // Keep leased, changed or unverified payloads. Do not swallow cancellation or I/O errors.
            Ok(None) => {}
            Err(e)
                if matches!(e.raw_os_error(), Some(32 | 33))
                    || matches!(
                        e.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                    ) => {}
            Err(e) => return Err(e),
        }
    }
    Ok((removed, freed))
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "clipboard_cache_tests.rs"]
mod tests;
