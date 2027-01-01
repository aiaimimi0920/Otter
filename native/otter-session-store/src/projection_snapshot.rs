//! Fully decode sender snapshots once; compressed PNG, Base64, and decoded pixels all use original shared budgets.
use crate::{
    image_decode::projection::{MAX_PIXELS, MAX_PNG},
    loom_base64::Encoded,
    pixels::Pixels,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Path,
    Lock,
    Read,
    Format,
    Limit,
    Changed,
    Write,
    RecoveryRetained,
    Snapshot,
    Identity,
    Cancelled,
    Stopped,
    Busy,
    Response,
}

#[derive(Clone, Copy)]
pub enum Kind {
    Sticker,
    Art,
}
impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sticker => "sticker",
            Self::Art => "art",
        }
    }
}

pub struct Frame {
    pub png: Pixels,
    pub width: u32,
    pub height: u32,
    pub kind: Kind,
}

fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Stopped)
    } else {
        Ok(())
    }
}

pub struct Snapshot {
    encoded: Encoded,
    pub width: u32,
    pub height: u32,
    pub digest: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wire<'a> {
    pub image_base64: &'a str,
    pub width: u32,
    pub height: u32,
}
otter_core::impl_json_object! {
    for Wire<'a> (deny_unknown) {
        req "imageBase64" => image_base64: &'a str,
        req "width" => width: u32,
        req "height" => height: u32,
    }
}
impl Snapshot {
    pub fn from_png(
        png: &Pixels,
        width: u32,
        height: u32,
        cancel: &AtomicBool,
    ) -> Result<Self, Error> {
        let digest = Self::validated_digest(png, width, height, cancel)?;
        let encoded = crate::loom_base64::encode(png, cancel).map_err(|_| {
            if cancel.load(Ordering::Acquire) {
                Error::Stopped
            } else {
                Error::Limit
            }
        })?;
        check(cancel)?;
        Ok(Self {
            encoded,
            width,
            height,
            digest,
        })
    }
    fn validated_digest(
        png: &Pixels,
        width: u32,
        height: u32,
        cancel: &AtomicBool,
    ) -> Result<String, Error> {
        check(cancel)?;
        if png.len() > MAX_PNG
            || !png.starts_with(b"\x89PNG\r\n\x1a\n")
            || width == 0
            || height == 0
            || width > 8192
            || height > 8192
            || u64::from(width) * u64::from(height) > MAX_PIXELS
        {
            return Err(Error::Snapshot);
        }
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() }
            .map_err(|_| Error::Snapshot)?;
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        let _apartment = Apartment;
        let stopped = crate::blur::cancel_check(cancel);
        let decoded = crate::image_decode::Image::from_projection_png(png, width, height, &stopped)
            .map_err(|_| {
                if stopped() {
                    Error::Stopped
                } else {
                    Error::Snapshot
                }
            })?;
        drop(decoded);
        let mut digest = Sha256::new();
        for chunk in png.chunks(48 * 1024) {
            check(cancel)?;
            digest.update(chunk);
        }
        check(cancel)?;
        Ok(format!("{:x}", digest.finalize()))
    }
    /// Previews consume only digests/dimensions; still fully validate pixels without producing unused Base64.
    pub fn inspect(wire: &Wire<'_>, cancel: &AtomicBool) -> Result<String, Error> {
        let png = Self::decode_png(wire, cancel)?;
        Self::validated_digest(&png, wire.width, wire.height, cancel)
    }
    pub fn decode(wire: Wire<'_>, cancel: &AtomicBool) -> Result<Self, Error> {
        let png = Self::decode_png(&wire, cancel)?;
        Self::from_png(&png, wire.width, wire.height, cancel)
    }
    /// Signature/dimension-verified immutable snapshots still use the same bounded Base64 entry, without a second codec.
    pub fn png(&self, cancel: &AtomicBool) -> Result<Pixels, Error> {
        Self::decode_png(&self.wire(), cancel)
    }
    fn decode_png(wire: &Wire<'_>, cancel: &AtomicBool) -> Result<Pixels, Error> {
        check(cancel)?;
        if wire.image_base64.is_empty() || wire.image_base64.len() > MAX_PNG.div_ceil(3) * 4 {
            return Err(Error::Snapshot);
        }
        let capacity = wire.image_base64.len().div_ceil(4) * 3;
        let mut lease = crate::pixels::reserve(capacity).ok_or(Error::Limit)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(capacity)
            .map_err(|_| Error::Limit)?;
        if !lease.grow_to(bytes.capacity()) {
            return Err(Error::Limit);
        }
        STANDARD
            .decode_vec(wire.image_base64, &mut bytes)
            .map_err(|_| Error::Snapshot)?;
        check(cancel)?;
        Ok(Pixels::from_reserved(bytes, lease))
    }
    fn wire(&self) -> Wire<'_> {
        Wire {
            image_base64: self.encoded.as_str(),
            width: self.width,
            height: self.height,
        }
    }
}
impl Serialize for Snapshot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.wire().serialize(serializer)
    }
}
