//! One immutable compressed file admitted with its decoded pixels in a formal Art result.
use super::{image::Image, loom_output_inline, Apartment};
use crate::{pixels::Pixels, session_file_write::Staged};
use serde_json::Value;
use std::{
    io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    core::{w, Error, Result, PCWSTR},
    Win32::{
        Foundation::{E_ABORT, E_INVALIDARG},
        Graphics::Imaging::{GUID_ContainerFormatJpeg, GUID_ContainerFormatPng},
    },
};

const LIMIT: usize = 32 * 1024 * 1024;
#[derive(Clone, Copy)]
enum Format {
    Png,
    Jpeg,
}

#[derive(Clone)]
pub(in crate::desktop) struct File {
    bytes: Pixels,
    format: Format,
}

impl File {
    pub(super) fn decode(value: &Value, cancel: &AtomicBool) -> Result<(Image, Self)> {
        let mime = value["mime"].as_str().unwrap_or("");
        let (format, container) = match mime {
            "image/png" => (Format::Png, GUID_ContainerFormatPng),
            "image/jpeg" => (Format::Jpeg, GUID_ContainerFormatJpeg),
            _ => {
                return Err(Error::new(
                    E_INVALIDARG,
                    "Unsupported encoded Art file format",
                ))
            }
        };
        let data = value["dataBase64"].as_str().unwrap_or("");
        if data.len() > LIMIT.div_ceil(3) * 4 {
            return Err(Error::new(
                E_INVALIDARG,
                "Encoded Art file exceeds transfer limit",
            ));
        }
        let bytes = loom_output_inline::decode_bytes(mime, data, cancel)?;
        if bytes.len() > LIMIT {
            return Err(Error::new(
                E_INVALIDARG,
                "Encoded Art file exceeds transfer limit",
            ));
        }
        let _apartment = Apartment::new()?;
        let stopped = || cancel.load(Ordering::Acquire);
        let image = Image::from_encoded_container(&bytes, container, &stopped)?;
        if stopped() {
            return Err(Error::new(E_ABORT, "Encoded Art file cancelled"));
        }
        Ok((image, Self { bytes, format }))
    }

    pub(super) fn len(&self) -> usize {
        self.bytes.len()
    }

    pub(super) fn dialog_format(&self) -> (&'static str, PCWSTR, PCWSTR) {
        match self.format {
            Format::Png => ("Otter_Art_result.png", w!("PNG\0*.png\0\0"), w!("png")),
            Format::Jpeg => (
                "Otter_Art_result.jpg",
                w!("JPEG\0*.jpg;*.jpeg\0\0"),
                w!("jpg"),
            ),
        }
    }

    pub(in crate::desktop) fn save(&self, path: &Path, cancel: &AtomicBool) -> io::Result<()> {
        let extension = path.extension();
        let accepts = |suffix| extension.is_some_and(|ext| ext.eq_ignore_ascii_case(suffix));
        if !match self.format {
            Format::Png => accepts("png"),
            Format::Jpeg => accepts("jpg") || accepts("jpeg"),
        } {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Art file extension mismatch",
            ));
        }
        Staged::prepare_bytes(path, self.bytes.clone(), cancel)?.commit_new(cancel)?;
        Ok(())
    }
}
