//! Non-destructive vector annotation sidecar persistence for CaptureHistory under `<profile>/history-images/<digest>.vec.json`.
//! Reuses Otter's `session_vector_write` / `session_vectors` codec so restored pins keep live editable annotations.
use super::originals;
use crate::{
    blur::{BlurError, Region},
    blur_image::BlurImage,
    editor::Editor,
    image_decode::Image,
    pixels::{self, Pixels},
    session_vector_write::{self, Error as WriteError},
    session_vectors::{self, Error as ReadError, TextMetrics},
};
use serde_json::value::RawValue;
use std::{
    collections::{HashMap, HashSet},
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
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

pub(crate) const MAX_VECTOR_BYTES: usize = 2 * 1024 * 1024;

pub(crate) fn has_persisted_vectors(editor: &Editor) -> bool {
    !editor.elements().is_empty()
        || editor.spotlight_percent() != 60
        || editor.spotlight_blur_px() != 0
}

pub(crate) fn encode_editor(
    editor: &Editor,
    local_fields: Option<&RawValue>,
    cancel: &AtomicBool,
) -> Result<Option<Pixels>, String> {
    if local_fields.is_none() && !has_persisted_vectors(editor) {
        return Ok(None);
    }
    let bytes = session_vector_write::encode(editor, local_fields, |text| {
        if cancel.load(Ordering::Acquire) {
            return Err(WriteError::Cancelled);
        }
        crate::desktop::measure_flip_metrics(text)
            .map(|metrics| metrics.baseline_from_top)
            .map_err(|_| WriteError::Geometry)
    })
    .map_err(|e| format!("History vector encode failed: {e:?}"))?;
    if bytes.len() > MAX_VECTOR_BYTES {
        return Err("History vector sidecar exceeds 2 MiB budget".into());
    }
    let lease = pixels::reserve(bytes.capacity()).ok_or("History vector budget exhausted")?;
    Ok(Some(Pixels::from_reserved(bytes, lease)))
}

pub(crate) fn restore_editor(
    bytes: &[u8],
    base: &Image,
    cancel: &AtomicBool,
) -> Result<Editor, String> {
    if bytes.is_empty() || bytes.len() > MAX_VECTOR_BYTES {
        return Err("History vector sidecar size out of bounds".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "History vector sidecar is not UTF-8")?;
    let raw = RawValue::from_string(text.to_owned()).map_err(|e| e.to_string())?;
    let mut blur_cache: HashMap<u32, BlurImage> = HashMap::new();
    let restored = session_vectors::restore_with_resources(
        Some(&raw),
        |annotation| {
            if cancel.load(Ordering::Acquire) {
                return Err(ReadError::Cancelled);
            }
            let size = unsafe { crate::desktop::measure_annotation_text(annotation) }
                .map_err(|_| ReadError::Geometry)?;
            let metrics = crate::desktop::measure_flip_metrics(annotation)
                .map_err(|_| ReadError::Geometry)?;
            Ok(TextMetrics {
                size,
                baseline: metrics.baseline_from_top,
            })
        },
        |strength| {
            if cancel.load(Ordering::Acquire) {
                return Err(ReadError::Cancelled);
            }
            let key = strength.to_bits();
            if let Some(cached) = blur_cache.get(&key) {
                return Ok(cached.clone());
            }
            let image = BlurImage::prepare_atomic(
                &base.pixels,
                (base.width, base.height),
                Region {
                    x: 0,
                    y: 0,
                    width: base.width,
                    height: base.height,
                },
                strength,
                None,
                cancel,
            )
            .map_err(|error| match error {
                BlurError::Cancelled => ReadError::Cancelled,
                BlurError::BudgetExceeded => ReadError::EffectBudget,
                _ => ReadError::Geometry,
            })?;
            blur_cache
                .try_reserve(1)
                .map_err(|_| ReadError::EffectBudget)?;
            blur_cache.insert(key, image.clone());
            Ok(image)
        },
    )
    .map_err(|e| format!("History vector restore failed: {e:?}"))?;
    let mut editor = restored
        .editor
        .duplicate_snapshot_with_fallback_base(crate::erase_layers::Layers {
            size: (base.width, base.height),
            base: base.pixels.clone(),
            annotations: None,
            annotation_size: None,
        })
        .map_err(|e| format!("History vector base binding failed: {e:?}"))?;
    editor
        .hydrate_inpaint(&base.pixels, (base.width, base.height), || {
            cancel.load(Ordering::Acquire)
        })
        .map_err(|e| format!("History vector repair failed: {e:?}"))?;
    Ok(editor)
}

fn verified(key: &str, bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.len() <= MAX_VECTOR_BYTES && originals::digest(bytes) == key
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
            "History vector file must be a regular non-reparse file",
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

pub(crate) fn write(profile_root: &Path, key: &str, bytes: &[u8]) -> Result<(), String> {
    if !originals::valid_digest(key) || !verified(key, bytes) {
        return Err("Invalid history vector sidecar".into());
    }
    let folder = originals::dir(profile_root);
    let _directories = crate::profile_directory::pin(&folder).map_err(|e| e.to_string())?;
    // MoveFileExW needs the extended path even when only the temporary leaf exceeds MAX_PATH.
    let folder = std::fs::canonicalize(folder).map_err(|e| e.to_string())?;
    let name = format!("{key}.vec.json");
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
        file.write_all(bytes).map_err(|e| e.to_string())?;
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

fn read_bytes(profile_root: &Path, key: &str) -> io::Result<Pixels> {
    let folder = originals::dir(profile_root);
    let _directories = crate::profile_directory::pin_existing(&folder)?;
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(folder.join(format!("{key}.vec.json")))?;
    let size = verify_regular_file(&file)?;
    if size == 0 || size > MAX_VECTOR_BYTES as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "History vector sidecar size out of bounds",
        ));
    }
    let lease = pixels::reserve(size as usize)
        .ok_or_else(|| io::Error::other("History vector read budget exhausted"))?;
    let mut buf = vec![0u8; size as usize];
    file.read_exact(&mut buf)?;
    if !verified(key, &buf) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "History vector digest mismatch",
        ));
    }
    Ok(Pixels::from_reserved(buf, lease))
}

pub(crate) fn read(
    profile_root: Option<&Path>,
    key: Option<&str>,
    pending: Option<&Pixels>,
) -> Option<Pixels> {
    if let Some(bytes) = pending {
        return verified(key?, bytes).then(|| bytes.clone());
    }
    read_bytes(profile_root?, key.filter(|k| originals::valid_digest(k))?).ok()
}

pub(crate) fn prune(profile_root: &Path, active: &[super::Screenshot]) {
    let folder = originals::dir(profile_root);
    let Ok(_directories) = crate::profile_directory::pin_existing(&folder) else {
        return;
    };
    let keep: HashSet<&str> = active
        .iter()
        .filter_map(|s| s.vector_digest.as_deref())
        .collect();
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        let name = entry.file_name();
        let retired = name.to_str().is_some_and(|n| {
            n.strip_suffix(".vec.json")
                .is_some_and(|key| originals::valid_digest(key) && !keep.contains(key))
                || n.split_once(".vec.json.").is_some_and(|(key, rest)| {
                    originals::valid_digest(key) && originals::temp_suffix(rest)
                })
        });
        if ft.is_file() && retired {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
