//! Schema 2 stores only a bounded layer manifest. A digest is never a path or a URL.
use crate::{pixels::DECODED_PIXEL_LIMIT, viewport::checked_image_bytes};
use otter_runtime::pin_layers::MAX_LAYERS;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{HashMap, HashSet};

pub(crate) const FIELD: &str = "otterNativePinLayers";
pub(crate) const FORMAT: &str = "otterNativeLayerFormat";

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Manifest {
    pub size: (u32, u32),
    pub selected: u64,
    pub layers: Vec<Record>,
}
otter_core::impl_json_object! {
    for Manifest (deny_unknown) {
        req "size" => size: (u32, u32),
        req "selected" => selected: u64,
        req "layers" => layers: Vec<Record> [with layers],
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Record {
    pub id: u64,
    pub name: String,
    pub size: (u32, u32),
    pub offset: (i32, i32),
    pub visible: bool,
    pub locked: bool,
    pub opacity: u8,
    pub sha256: String,
}
otter_core::impl_json_object! {
    for Record (deny_unknown) {
        req "id" => id: u64,
        req "name" => name: String,
        req "size" => size: (u32, u32),
        req "offset" => offset: (i32, i32),
        req "visible" => visible: bool,
        req "locked" => locked: bool,
        req "opacity" => opacity: u8,
        req "sha256" => sha256: String,
    }
}

fn layers<'de, D: Deserializer<'de>>(decoder: D) -> Result<Vec<Record>, D::Error> {
    super::bounded::<D, Record, MAX_LAYERS>(decoder)
}

pub(crate) fn present<'de, D: Deserializer<'de>>(decoder: D) -> Result<Option<Manifest>, D::Error> {
    use serde::de::Error;
    let raw = <&serde_json::value::RawValue>::deserialize(decoder)?;
    if raw.get().len() > 128 * 1024 {
        return Err(D::Error::custom("Pin layer manifest too large"));
    }
    let manifest = serde_json::from_str(raw.get()).map_err(D::Error::custom)?;
    Ok(Some(manifest))
}

/// Check the reachable decoded working set before admitting any disk reads. The
/// actual allocations still require live global leases (including other windows).
pub(crate) fn admitted(windows: &[crate::session_window::Window<'_>]) -> bool {
    let mut remaining = DECODED_PIXEL_LIMIT;
    let mut resources = HashMap::new();
    let mut charge = |(w, h)| {
        let Some(next) = checked_image_bytes(w, h).and_then(|n| remaining.checked_sub(n)) else {
            return false;
        };
        remaining = next;
        true
    };
    for window in windows {
        let Some(manifest) = &window.otter_native_pin_layers else {
            continue;
        };
        if window.is_art()
            || window.src.is_some()
            || window.preview_src.is_some()
            || !crate::session_crop::valid_pin_grid(window)
            || !charge(manifest.size)
        {
            return false;
        }
        let mut ids = HashSet::new();
        for layer in &manifest.layers {
            if layer.id == 0
                || !ids.insert(layer.id)
                || layer.name.trim().is_empty()
                || layer.offset.0.unsigned_abs() > 65536
                || layer.offset.1.unsigned_abs() > 65536
                || layer.name.chars().count() > 128
                || layer.name.chars().any(char::is_control)
                || layer.sha256.len() != 64
                || !layer
                    .sha256
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            {
                return false;
            }
            if let Some(size) = resources.insert(&layer.sha256, layer.size) {
                if size != layer.size {
                    return false;
                }
            } else if !charge(layer.size) {
                return false;
            }
        }
        if !ids.contains(&manifest.selected) {
            return false;
        }
    }
    true
}

pub(crate) fn supported(schema: u32, format: u32) -> bool {
    matches!((schema, format), (0 | 1, 0) | (2, 1))
}
