//! Collaboration records and bounded digests of the same canonical contents; stream image strings without Base64 copies.
use super::*;
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Stored<T = Snapshot> {
    snapshot: T,
    content_digest: String,
}
otter_core::impl_json_object! {
    for Stored (deny_unknown) {
        req "snapshot" => snapshot: Snapshot,
        req "contentDigest" => content_digest: String,
    }
}
const TEXT: [&str; 4] = [
    "src",
    "previewSrc",
    "filePath",
    "rasterizedAnnotationLayerSrc",
];
const JSON: [&str; 2] = ["annotationState", "imageEditState"];
fn digest<'a>(
    mut text: impl FnMut(&str) -> Option<&'a str>,
    mut json: impl FnMut(&str) -> Result<Option<Cow<'a, Value>>, Error>,
    size: (f64, f64),
) -> Result<String, Error> {
    let mut hash = Sha256::new();
    hash.update(b"neuro.otter.projection-edit-workspace-content.v1\0");
    for key in TEXT {
        hash.update(key.as_bytes());
        match text(key) {
            Some(value) => {
                hash.update([1]);
                hash.update((value.len() as u64).to_le_bytes());
                hash.update(value.as_bytes());
            }
            None => hash.update([0]),
        }
    }
    for key in JSON {
        hash.update(key.as_bytes());
        // Parsed Value normalizes key order/whitespace; compare neither RawValue lexemes nor f32 approximations.
        crate::json_utf8::to_dyn_writer(&mut hash, &json(key)?.as_deref())
            .map_err(|_| Error::Format)?;
    }
    hash.update(size.0.to_le_bytes());
    hash.update(size.1.to_le_bytes());
    Ok(format!("{:x}", hash.finalize()))
}
pub(super) fn install(snapshot: &Snapshot, fields: &mut Map<String, Value>) -> Result<(), Error> {
    let reference = if fields.get("minified").and_then(Value::as_bool) == Some(true) {
        fields
            .get("savedRect")
            .and_then(Value::as_object)
            .unwrap_or(&*fields)
    } else {
        &*fields
    };
    let size = (
        reference
            .get("w")
            .and_then(Value::as_f64)
            .ok_or(Error::Format)?,
        reference
            .get("h")
            .and_then(Value::as_f64)
            .ok_or(Error::Format)?,
    );
    let content_digest = digest(
        |key| fields.get(key).and_then(Value::as_str),
        |key| Ok(fields.get(key).map(Cow::Borrowed)),
        size,
    )?;
    let value = serde_json::to_value(Stored {
        snapshot,
        content_digest,
    })
    .map_err(|_| Error::Format)?;
    if otter_core::json_utf8::to_vec(&value).map_or(true, |v| v.len() > MAX_RECORD) {
        return Err(Error::Limit);
    }
    fields.insert(FIELD.into(), value);
    Ok(())
}
pub(super) fn read(
    raw: &RawValue,
    window: &crate::session_window::Window<'_>,
) -> Result<Snapshot, Error> {
    if raw.get().len() > MAX_RECORD {
        return Err(Error::Limit);
    }
    let stored: Stored = serde_json::from_str(raw.get()).map_err(|_| Error::Format)?;
    let frame = window.expanded_rect().ok_or(Error::Format)?;
    let content = digest(
        |key| match key {
            "src" => window.src.as_deref(),
            "previewSrc" => window.preview_src.as_deref(),
            "filePath" => window.file_path.as_deref(),
            "rasterizedAnnotationLayerSrc" => window.rasterized_annotation_layer_src.as_deref(),
            _ => None,
        },
        |key| {
            let raw = match key {
                "annotationState" => window.annotation_state,
                _ => window.image_edit_state,
            };
            raw.map(|raw| serde_json::from_str(raw.get()).map_err(|_| Error::Format))
                .transpose()
                .map(|value| value.map(Cow::Owned))
        },
        (frame.w, frame.h),
    )?;
    if !super::super::hex(&stored.content_digest, 64) || content != stored.content_digest {
        return Err(Error::ContentChanged);
    }
    Ok(stored.snapshot)
}
