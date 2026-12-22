//! Standalone flat-sticker encoder for archiving Quick Access items directly into the Recycle Bin.
use super::{encode_content, merge_document, Document};
use crate::{session_write, workspace_id::UnitId};
use serde_json::Map;
use std::sync::atomic::{AtomicBool, Ordering};

pub(in crate::desktop::application) fn encode_standalone_sticker(
    unit: &UnitId,
    image: crate::desktop::image::Image,
    origin: windows::Win32::Foundation::POINT,
    space: crate::session_placement::Space,
    cancel: &AtomicBool,
) -> Result<crate::pixels::Pixels, session_write::Error> {
    if cancel.load(Ordering::Acquire) {
        return Err(session_write::Error::Cancelled);
    }
    let _apartment = crate::desktop::Apartment::new().map_err(|_| session_write::Error::Window)?;
    let editor = crate::editor::Editor::with_layers(crate::erase_layers::Layers {
        size: (image.width, image.height),
        base: image.pixels.clone(),
        annotation_size: None,
        annotations: None,
    })
    .map_err(|_| session_write::Error::Window)?;
    let mut doc = Document {
        node_settings: None,
        extensions: None,
        output_images: Vec::new(),
        outputs: None,
        capture_original: None,
        capture_meta: None,
        unit: unit.clone(),
        editor,
        frame: crate::pin_geometry::PinRect {
            x: origin.x,
            y: origin.y,
            width: image.width,
            height: image.height,
        },
        viewport: crate::viewport::Viewport::default(),
        dpi: 96,
        minified: None,
        transition: None,
        normal_opacity: 1.0,
        pin_locked: false,
        mini_opacity: 1.0,
        frame_style: None,
        pinned: true,
        art: false,
        local_art_id: None,
        local_art_ports: None,
        group: None,
        parameters: None,
        sticker: None,
        execution: None,
        restored_source: None,
        restored_source_rasterized_crop: false,
        local_image: Some(image),
    };
    let mut fields = merge_document(&mut doc, Map::new(), space, &[])?;
    otter_core::btree::json_put(&mut fields, "id", unit.as_str().into());
    let candidate = encode_content(doc, fields, space, cancel)?;
    session_write::encode_bounded(&candidate, cancel)
}
