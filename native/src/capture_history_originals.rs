//! Lossless full-resolution PNG storage for capture history under `<profile>/history-images/`.
//! Keeps `history.json` lightweight while allowing 1:1 pixel-exact pin restoration and drag-out.
#[path = "capture_history_originals_codec.rs"]
mod codec;

use codec::MAX_ORIGINAL_BYTES;
pub(crate) use codec::{decode_png, encode_png, straight_bgra_preview};

use crate::image_decode::Image;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fmt::Write as _,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Storage::FileSystem::{
            MoveFileExW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_SHARE_DELETE, FILE_SHARE_READ, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        },
        System::Com::CoCreateGuid,
    },
};

const DIR_NAME: &str = "history-images";

pub(crate) fn dir(profile_root: &Path) -> PathBuf {
    profile_root.join(DIR_NAME)
}

pub(crate) fn digest(png: &[u8]) -> String {
    let mut key = String::with_capacity(64);
    for byte in Sha256::digest(png) {
        let _ = write!(&mut key, "{byte:02x}");
    }
    key
}

pub(crate) fn valid_digest(key: &str) -> bool {
    key.len() == 64
        && key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn verified(key: &str, png: &[u8]) -> bool {
    png.starts_with(b"\x89PNG\r\n\x1a\n") && digest(png) == key
}

struct TempCleanup(Option<PathBuf>);
impl Drop for TempCleanup {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn verify_regular_file(file: &File) -> io::Result<u64> {
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "History original must be a regular non-reparse file",
        ));
    }
    Ok(meta.len())
}

fn wide_nul(path: &Path) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Path has NUL"));
    }
    wide.push(0);
    Ok(wide)
}

pub(crate) fn write(profile_root: &Path, key: &str, png: &[u8]) -> Result<(), String> {
    if !valid_digest(key) || png.len() > MAX_ORIGINAL_BYTES || !verified(key, png) {
        return Err("Invalid history original PNG".into());
    }
    let folder = dir(profile_root);
    let _directories = crate::profile_directory::pin(&folder).map_err(|e| e.to_string())?;
    // MoveFileExW needs the extended path even when only the temporary leaf exceeds MAX_PATH.
    let folder = std::fs::canonicalize(folder).map_err(|e| e.to_string())?;
    let name = format!("{key}.png");
    let guid = unsafe { CoCreateGuid().map_err(|e| e.to_string())? };
    let tmp = folder.join(format!("{name}.{guid:?}.tmp"));
    let mut guard;
    {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        guard = TempCleanup(Some(tmp.clone()));
        verify_regular_file(&file).map_err(|e| e.to_string())?;
        file.write_all(png).map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
    }
    let dest = folder.join(name);
    let (src_w, dst_w) = (
        wide_nul(&tmp).map_err(|e| e.to_string())?,
        wide_nul(&dest).map_err(|e| e.to_string())?,
    );
    unsafe {
        MoveFileExW(
            PCWSTR(src_w.as_ptr()),
            PCWSTR(dst_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
        .map_err(|e| e.to_string())?;
    }
    let _ = guard.0.take();
    Ok(())
}

fn read_bytes(profile_root: &Path, key: &str) -> io::Result<crate::pixels::Pixels> {
    let folder = dir(profile_root);
    let _directories = crate::profile_directory::pin_existing(&folder)?;
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(folder.join(format!("{key}.png")))?;
    let size = verify_regular_file(&file)?;
    if size == 0 || size > MAX_ORIGINAL_BYTES as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "History PNG size out of bounds",
        ));
    }
    let lease = crate::pixels::reserve(size as usize)
        .ok_or_else(|| io::Error::other("History original read budget exhausted"))?;
    let mut buf = vec![0u8; size as usize];
    file.read_exact(&mut buf)?;
    if !verified(key, &buf) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "History PNG digest mismatch",
        ));
    }
    Ok(crate::pixels::Pixels::from_reserved(buf, lease))
}

/// Pending and on-disk originals must match the same immutable content key.
/// Missing, corrupt or temporarily unavailable originals fall back to the row's own thumbnail.
pub(crate) fn raw_png(
    profile_root: Option<&Path>,
    key: Option<&str>,
    pending: Option<&crate::pixels::Pixels>,
) -> Option<crate::pixels::Pixels> {
    if let Some(bytes) = pending {
        return (bytes.len() <= MAX_ORIGINAL_BYTES && verified(key?, bytes)).then(|| bytes.clone());
    }
    read_bytes(profile_root?, key.filter(|key| valid_digest(key))?).ok()
}

pub(crate) fn load(
    profile_root: Option<&Path>,
    key: Option<&str>,
    pending: Option<&crate::pixels::Pixels>,
    fallback: &Image,
) -> Image {
    raw_png(profile_root, key, pending)
        .and_then(|bytes| decode_png(&bytes).ok())
        .unwrap_or_else(|| fallback.clone())
}

pub(super) fn temp_suffix(rest: &str) -> bool {
    let Some(guid) = rest.strip_suffix(".tmp") else {
        return false;
    };
    guid.len() == 36
        && guid.bytes().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

pub(crate) fn prune(profile_root: &Path, active: &[super::Screenshot]) {
    let folder = dir(profile_root);
    let Ok(_directories) = crate::profile_directory::pin_existing(&folder) else {
        return;
    };
    let keep: HashSet<&str> = active
        .iter()
        .filter_map(|s| s.original_digest.as_deref())
        .collect();
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        let name = entry.file_name();
        let retired = name.to_str().is_some_and(|n| {
            n.strip_suffix(".png")
                .is_some_and(|key| valid_digest(key) && !keep.contains(key))
                || n.split_once(".png.")
                    .is_some_and(|(key, rest)| valid_digest(key) && temp_suffix(rest))
        });
        if ft.is_file() && retired {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
