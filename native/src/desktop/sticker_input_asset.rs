//! The sole file worker reads files only after user selection; inline restore treats neither filenames nor URLs as read permission.
use super::super::{image::Image, Apartment};
use crate::image_decode::ImageDecodeExt as _;
use crate::sticker_image_params::{checked_image, InlineImage, MAX_FILENAME_BYTES, MAX_FILE_BYTES};
use crate::ui_text::text as tr;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    io::Read,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::{
    core::{Error, Result},
    Win32::Foundation::{E_ABORT, E_INVALIDARG},
};

pub(in crate::desktop) struct Asset {
    pub uri: String,
    pub filename: String,
    pub image: Image,
    _uri_lease: crate::byte_budget::Lease,
}
fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::new(E_ABORT, tr("parameter-import-cancelled")))
    } else {
        Ok(())
    }
}
fn invalid(message: impl AsRef<str>) -> Error {
    Error::new(E_INVALIDARG, message.as_ref())
}
fn mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}
impl Asset {
    pub fn load(path: &Path, cancel: &AtomicBool) -> Result<Arc<Self>> {
        check(cancel)?;
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid(tr("app-sticker-filename-invalid")))?
            .to_owned();
        if filename.len() > MAX_FILENAME_BYTES || filename.chars().any(char::is_control) {
            return Err(invalid(tr("app-sticker-filename-invalid")));
        }
        let mut file = std::fs::File::open(path).map_err(|e| invalid(e.to_string()))?;
        let metadata = file.metadata().map_err(|e| invalid(e.to_string()))?;
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_FILE_BYTES as u64 {
            return Err(invalid(tr("app-sticker-file-limit")));
        }
        let length = metadata.len() as usize;
        let mut raw_lease =
            crate::pixels::reserve(length).ok_or_else(|| invalid(tr("app-sticker-read-memory")))?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(length)
            .map_err(|_| invalid(tr("app-sticker-read-memory")))?;
        if !raw_lease.grow_to(bytes.capacity()) {
            return Err(invalid(tr("app-sticker-read-memory")));
        }
        bytes.resize(length, 0);
        file.read_exact(&mut bytes)
            .map_err(|e| invalid(e.to_string()))?;
        if file
            .read(&mut [0u8; 1])
            .map_err(|e| invalid(e.to_string()))?
            != 0
        {
            return Err(invalid(tr("app-sticker-file-changed")));
        }
        check(cancel)?;
        let mime = mime(&bytes).ok_or_else(|| invalid(tr("app-sticker-file-format")))?;
        let _apartment = Apartment::new()?;
        let image = Image::from_sticker(&bytes, cancel)?;
        check(cancel)?;
        let prefix = format!("data:{mime};base64,");
        let capacity = prefix.len()
            + base64::encoded_len(bytes.len(), true)
                .ok_or_else(|| invalid(tr("app-sticker-encode-memory")))?;
        let mut uri_lease = crate::pixels::reserve(capacity)
            .ok_or_else(|| invalid(tr("app-sticker-encode-memory")))?;
        let mut uri = String::new();
        uri.try_reserve_exact(capacity)
            .map_err(|_| invalid(tr("app-sticker-encode-memory")))?;
        if !uri_lease.grow_to(uri.capacity()) {
            return Err(invalid(tr("app-sticker-encode-memory")));
        }
        uri.push_str(&prefix);
        STANDARD.encode_string(&bytes, &mut uri);
        check(cancel)?;
        Ok(Arc::new(Self {
            uri,
            filename,
            image,
            _uri_lease: uri_lease,
        }))
    }
    pub fn restore(uri: &str, filename: &str, cancel: &AtomicBool) -> Result<Arc<Self>> {
        check(cancel)?;
        Self::restore_checked(checked_image(uri).map_err(invalid)?, filename, cancel)
    }
    pub fn restore_checked(
        image: InlineImage<'_>,
        filename: &str,
        cancel: &AtomicBool,
    ) -> Result<Arc<Self>> {
        check(cancel)?;
        let (declared, encoded) = image.parts();
        // Share bounded encoding buffers and budget leases with Loom without broadening its MIME allowlist.
        let bytes = super::super::loom_output_inline::decode_bytes(declared, encoded, cancel)?;
        if bytes.len() > MAX_FILE_BYTES || mime(&bytes) != Some(declared) {
            return Err(invalid(tr("app-sticker-inline-invalid")));
        }
        let _apartment = Apartment::new()?;
        let image = Image::from_sticker(&bytes, cancel)?;
        check(cancel)?;
        let capacity = format!("data:{declared};base64,").len() + encoded.len();
        let mut uri_lease = crate::pixels::reserve(capacity)
            .ok_or_else(|| invalid(tr("app-sticker-encode-memory")))?;
        let normalized = format!("data:{declared};base64,{encoded}");
        if !uri_lease.grow_to(normalized.capacity()) {
            return Err(invalid(tr("app-sticker-encode-memory")));
        }
        Ok(Arc::new(Self {
            uri: normalized,
            filename: filename.into(),
            image,
            _uri_lease: uri_lease,
        }))
    }
}
