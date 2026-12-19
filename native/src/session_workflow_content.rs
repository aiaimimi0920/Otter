//! Workflow content policy: filter parameters against matching capabilities and explicitly bake edited pins, never leak originals through fallback.
use super::{check, Content, Error, Snapshot};
use crate::{loom_capability::Capability, session_window::Window};
use serde_json::{Map, Value};
use std::sync::atomic::AtomicBool;

/// bake prepares original-resolution composition in the background; dimensions follow mainline minimized-pin savedRect rules.
pub fn prepare(
    saved: &[u8],
    revision: u64,
    catalog: &[Value],
    cancel: &AtomicBool,
    mut bake: impl FnMut(&Window<'_>, &Map<String, Value>, (f64, f64)) -> Result<String, Error>,
) -> Result<Snapshot, Error> {
    check(cancel)?;
    let document = crate::session_document::decode(saved).map_err(|_| Error::Session)?;
    prepare_from(
        &document,
        revision,
        catalog,
        cancel,
        |_, window, fields, size| bake(window, fields, size),
    )
}

pub(crate) fn prepare_from(
    document: &crate::session_document::Document<'_>,
    revision: u64,
    catalog: &[Value],
    cancel: &AtomicBool,
    mut bake: impl FnMut(usize, &Window<'_>, &Map<String, Value>, (f64, f64)) -> Result<String, Error>,
) -> Result<Snapshot, Error> {
    super::prepare_from(document, revision, cancel, |index, window, fields| {
        check(cancel)?;
        let parameters = parameters(window, catalog)?;
        let image = if requires_bake(window, fields)? {
            let size = if window.is_minified() {
                window
                    .saved_rect
                    .map(|rect| (rect.w, rect.h))
                    .unwrap_or((window.w, window.h))
            } else {
                (window.w, window.h)
            };
            let src = bake(index, window, fields, size)?;
            check(cancel)?;
            if src.len() > crate::session_document::MAX_SESSION_BYTES
                || !src.starts_with("data:image/")
            {
                return Err(Error::Content);
            }
            otter_core::json_map_lit! {
                "src" => src,
                "rasterizedAnnotationLayerSrc" => Value::Null,
            }
        } else {
            direct_image(window)
        };
        Ok(Content { parameters, image })
    })
}

pub(super) fn parameters(
    window: &Window<'_>,
    catalog: &[Value],
) -> Result<Map<String, Value>, Error> {
    if window.is_art() {
        let id = window.art_id.as_deref().ok_or(Error::Content)?;
        let mut matches = catalog
            .iter()
            .filter(|value| value["id"].as_str() == Some(id));
        let definition = matches.next().ok_or(Error::Content)?;
        if matches.next().is_some() {
            return Err(Error::Content);
        }
        let capability = Capability::new(definition).ok_or(Error::Content)?;
        let values = crate::session_parameters::restore(&capability, window.params)
            .map_err(|_| Error::Content)?;
        return Ok(otter_core::btree::json_map(values.entries().filter_map(
            |(id, value)| value.map(|value| (id.into(), value.clone())),
        )));
    }
    let mut parameters =
        crate::sticker_image_params::read(window.params).map_err(|_| Error::Content)?;
    if window.otter_native_pin_layers.is_some() {
        // A pre-layer manual image is not the committed composite.
        parameters.remove("image_path");
        parameters.remove("image_filename");
    }
    Ok(parameters)
}

fn direct_image(window: &Window<'_>) -> Map<String, Value> {
    let mut image = Map::new();
    if let Some(src) = &window.src {
        otter_core::btree::put_json(&mut image, "src", src.as_ref().into());
    }
    let file = window
        .file_path
        .as_deref()
        .filter(|value| !value.is_empty());
    if let Some(file) = file {
        otter_core::btree::put_json(&mut image, "filePath", file.into());
    }
    if file.is_none() {
        if let Some(preview) = window
            .preview_src
            .as_deref()
            .filter(|value| !value.is_empty() && Some(*value) != window.src.as_deref())
        {
            otter_core::btree::put_json(&mut image, "previewSrc", preview.into());
        }
    }
    otter_core::btree::put_json(
        &mut image,
        "rasterizedAnnotationLayerSrc",
        window
            .rasterized_annotation_layer_src
            .as_deref()
            .filter(|value| !value.is_empty())
            .map(Value::from)
            .unwrap_or(Value::Null),
    );
    image
}

/// Match requiresBakedStickerSyncImage; malformed structures must not be skipped as requiring no baking.
fn requires_bake(window: &Window<'_>, fields: &Map<String, Value>) -> Result<bool, Error> {
    if window.is_art() {
        return Ok(false);
    }
    if window.otter_native_pin_layers.is_some() {
        return Ok(true);
    }
    if let Some(annotation) = fields.get("annotationState").filter(|v| !v.is_null()) {
        let annotation = annotation.as_object().ok_or(Error::Content)?;
        if let Some(elements) = annotation.get("elements") {
            if !elements.as_array().ok_or(Error::Content)?.is_empty() {
                return Ok(true);
            }
        }
    }
    if window
        .rasterized_annotation_layer_src
        .as_deref()
        .is_some_and(|s| !s.is_empty())
        || window.opacity_normal.is_some_and(|value| value != 1.0)
    {
        return Ok(true);
    }
    let Some(edit) = fields.get("imageEditState").filter(|v| !v.is_null()) else {
        return Ok(false);
    };
    let edit = edit.as_object().ok_or(Error::Content)?;
    if let Some(strokes) = edit.get("contentEraseStrokes") {
        if !strokes.as_array().ok_or(Error::Content)?.is_empty() {
            return Ok(true);
        }
    }
    for key in [
        "cropRect",
        "sourceSize",
        "rotation",
        "flippedX",
        "flippedY",
        "borderWidth",
        "borderColor",
        "cornerRadius",
    ] {
        if edit.get(key).is_some_and(truthy) {
            return Ok(true);
        }
    }
    Ok(edit
        .get("beautify")
        .and_then(|v| v.get("enabled"))
        .is_some_and(truthy))
}
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|n| n != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_workflow_content_tests.rs"]
mod tests;
