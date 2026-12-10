//! Local blur resources for export: persistent frames and drawing radius jointly determine caches, without modifying active edit history.
use super::*;
use crate::blur_image::BlurImage;
use std::collections::HashMap;
#[path = "export_projection_active_blur.rs"]
mod active;
#[path = "export_blur_boxes.rs"]
mod boxes;
#[path = "export_blur_local.rs"]
mod local;
#[path = "export_blur_sampling.rs"]
mod sampling;
pub(in crate::desktop) use active::prepare_active;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "export_blur_local_resource_tests.rs"]
mod tests;

/// Restored-session exports must use persistent effect frames; without blur, do not parse annotations or allocate sampling textures.
pub(in crate::desktop) fn prepare_restored(
    image: &Image,
    editor: &Editor,
    geometry: &Frame,
    window: &crate::session_window::Window<'_>,
    restored_crop: Option<crate::session_crop::Restored>,
    cancel: &AtomicBool,
) -> Result<Editor> {
    check(cancel)?;
    let has_blur = editor.elements().iter().any(|stroke| stroke.blur.is_some());
    let needs_spot = editor.has_spotlight() && editor.spotlight_blur_px() > 0;
    if !has_blur && !needs_spot {
        return Ok(editor.export_snapshot());
    }
    let snapshot = if has_blur {
        let boxes = boxes::read(window.annotation_state, cancel)?;
        let edit: serde_json::Value = window
            .image_edit_state
            .map(|raw| serde_json::from_str(raw.get()))
            .transpose()
            .map_err(|_| Error::new(E_INVALIDARG, "Invalid blur edit state"))?
            .unwrap_or(serde_json::Value::Null);
        // Natural sources use the historical unflipped sampling contract. A saved
        // working grid already has the orientation and padding used by the editor.
        let original = if geometry.rasterized_source {
            image.clone()
        } else {
            sampling::original(
                image,
                (
                    edit["flippedX"].as_bool() == Some(true),
                    edit["flippedY"].as_bool() == Some(true),
                ),
                cancel,
            )?
        };
        let layout = Layout::for_frame(
            image,
            geometry,
            editor.crop_view().map(|crop| crop.source.rect),
        )?;
        let coordinates = if geometry.rasterized_source {
            local::Coordinates::WorkingGrid(geometry.logical)
        } else {
            local::Coordinates::Natural(restored_crop)
        };
        let mut cache = HashMap::<[u64; 5], BlurImage>::new();
        editor.export_snapshot_with_blur_strokes(|stroke| {
            check(cancel)?;
            let rect = boxes
                .get(stroke.annotation_id())
                .ok_or_else(|| Error::new(E_INVALIDARG, "Missing blur annotation identity"))?;
            let strength = stroke.blur.as_ref().unwrap().strength().round().max(1.0);
            let key = [
                rect.x.to_bits(),
                rect.y.to_bits(),
                rect.width.to_bits(),
                rect.height.to_bits(),
                strength.to_bits() as u64,
            ];
            if let Some(image) = cache.get(&key) {
                return Ok::<BlurImage, Error>(image.clone());
            }
            let image = local::prepare(&original, &layout, *rect, coordinates, strength, cancel)?;
            cache.try_reserve(1).map_err(|_| {
                Error::new(
                    windows::Win32::Foundation::E_OUTOFMEMORY,
                    "Cannot cache local blur texture",
                )
            })?;
            cache.insert(key, image.clone());
            Ok(image)
        })?
    } else {
        editor.export_snapshot()
    };
    attach_spotlight(image, editor, geometry, snapshot, cancel)
}

pub(in crate::desktop) fn attach_spotlight(
    image: &Image,
    editor: &Editor,
    geometry: &Frame,
    snapshot: Editor,
    cancel: &AtomicBool,
) -> Result<Editor> {
    if editor.has_spotlight() && editor.spotlight_blur_px() > 0 {
        let spot = active::prepare_spotlight(image, editor, geometry, None, cancel)?;
        snapshot
            .with_detached_spotlight_blur(spot)
            .map_err(|_| Error::new(E_INVALIDARG, "Invalid source-resolution spotlight blur"))
    } else {
        Ok(snapshot)
    }
}

pub(in crate::desktop) fn prepare_translation(
    translation: &super::super::super::translation_export_bake::Frozen,
    editor: &Editor,
    geometry: Option<&Frame>,
    cancel: &AtomicBool,
) -> Result<Option<Editor>> {
    let spotlight = editor.has_spotlight() && editor.spotlight_blur_px() > 0;
    if !spotlight && !editor.elements().iter().any(|s| s.blur.is_some()) {
        return Ok(None);
    }
    let image = &translation.0.base;
    let size = (image.width, image.height);
    let natural = Frame {
        sampling: editor
            .raster_base_projection()
            .map_or_else(Sampling::default, Sampling::Region),
        ..Frame::from(crate::crop_geometry::Size {
            width: f64::from(size.0),
            height: f64::from(size.1),
        })
    };
    let geometry = geometry.unwrap_or(&natural);
    // Sample exactly the content below annotation effects, never an old Editor base or HUD.
    let style = style::Snapshot::translation_only(translation.clone());
    let mut prepared =
        active::prepare_active_with_translation(image, editor, geometry, Some(&style), cancel)?;
    if spotlight {
        let spot = active::prepare_spotlight(image, editor, geometry, Some(&style), cancel)?;
        prepared = prepared
            .with_detached_spotlight_blur(spot)
            .map_err(|_| Error::new(E_INVALIDARG, "Invalid translation spotlight blur"))?;
    }
    Ok(Some(prepared))
}

/// Hydrate spotlight blur on a detached export snapshot when a restored session has not hydrated yet.
pub(in crate::desktop::export) fn hydrate_for_export(
    image: &Image,
    editor: &Editor,
    cancelled: impl Fn() -> bool,
) -> Result<Editor> {
    let layers = editor
        .layers()
        .cloned()
        .unwrap_or_else(|| crate::erase_layers::Layers {
            size: (image.width, image.height),
            base: image.pixels.clone(),
            annotation_size: None,
            annotations: None,
        });
    let composed = crate::raster_source::compose_in_frames(
        &layers,
        editor.raster_base_projection(),
        editor.annotation_frame(),
        &cancelled,
    )
    .map_err(failure)?;
    let (width, height) = layers.size;
    let spot = BlurImage::prepare_spotlight(
        &composed,
        (width, height),
        f32::from(editor.spotlight_blur_px()),
        editor.raster_base_projection(),
        cancelled,
    )
    .map_err(failure)?;
    editor
        .export_snapshot()
        .with_detached_spotlight_blur(spot)
        .map_err(|_| Error::new(E_INVALIDARG, "Invalid export spotlight blur"))
}

pub(in crate::desktop::export) fn needs_hydration(editor: &Editor) -> bool {
    editor.has_spotlight()
        && editor.spotlight_blur_px() > 0
        && editor.spotlight_blur_image().is_none()
}

fn check(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::new(
            windows::Win32::Foundation::E_ABORT,
            "Source blur cancelled",
        ))
    } else {
        Ok(())
    }
}

fn failure(error: crate::blur::BlurError) -> Error {
    Error::new(
        match error {
            crate::blur::BlurError::Cancelled => windows::Win32::Foundation::E_ABORT,
            crate::blur::BlurError::BudgetExceeded => windows::Win32::Foundation::E_OUTOFMEMORY,
            _ => E_INVALIDARG,
        },
        "Cannot prepare source-density blur",
    )
}
