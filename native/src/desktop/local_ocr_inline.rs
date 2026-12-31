//! Standalone offline WinRT OCR provenance bridge for reusing the `translation_*`
//! inline text-editing pipeline without requiring a Loom translation plugin.
use super::{
    canvas::Canvas,
    extension_document::Source,
    translation_export_bake::{Data, Map},
    translation_layer::Layer,
    translation_overrides::Table,
    State,
};
use crate::editor::{Editor, PinValue};
use serde_json::Value;
use std::{collections::VecDeque, sync::Arc};
use windows::core::Result;

/// Regenerate only local selection geometry, never a plugin command or a new
/// recognition proof. Saved documents contain changed rows only, so reopening
/// one cannot silently resurrect the other text from an old attachment.
pub(super) fn selection_rows(
    canvas: &Canvas,
    layer: &Layer,
) -> Option<crate::extension_visual::Visual> {
    let image = canvas.image.as_ref()?;
    let visible = canvas
        .editor
        .annotation_frame()
        .unwrap_or(crate::crop_geometry::Rect {
            x: 0.,
            y: 0.,
            width: image.width.into(),
            height: image.height.into(),
        });
    let region = layer.render.0.map.pixel_region(visible);
    // A saved edit survives a redaction, but its text must not be available
    // through selection/copy. Fail closed on malformed or excessive masks.
    let masks = canvas
        .editor
        .elements()
        .iter()
        .filter(|s| crate::editor::is_privacy_redaction(s))
        .take(257)
        .map(crate::group_bounds::bounds)
        .collect::<Option<Vec<_>>>()?;
    if masks.len() > 256 {
        return None;
    }
    let document = crate::viewport::Viewport {
        origin: Default::default(),
        scale: 1.,
    };
    let sx = image.width as f64 / region.width;
    let sy = image.height as f64 / region.height;
    let mut rows = Vec::new();
    for (i, (block, rendered)) in layer
        .blocks
        .items
        .iter()
        .zip(&layer.render.0.blocks)
        .enumerate()
    {
        if rendered.text.trim().is_empty() {
            continue;
        }
        let [left, top, right, bottom] = layer.rect(document, i);
        if masks
            .iter()
            .any(|m| m.low.x < right && m.high.x > left && m.low.y < bottom && m.high.y > top)
        {
            continue;
        }
        // Hit-test exactly the committed glyphs, including inserted suffixes.
        // The old machine text is evidence, never the clipboard value.
        let r = rendered.glyphs.occupied_rect();
        rows.push((
            block.index,
            otter_core::native_ocr_text::LineBox {
                left: (r.x as f64 - region.x) * sx,
                top: (r.y as f64 - region.y) * sy,
                width: r.width as f64 * sx,
                height: r.height as f64 * sy,
                text: rendered.text.clone(),
                words: vec![],
            },
            &rendered.glyphs,
        ));
    }
    if rows.is_empty() {
        return None;
    }
    let mut scene = otter_core::native_ocr_scene::selection_scene_with_fonts(
        image.width,
        image.height,
        rows.iter()
            .map(|(id, line, glyphs)| (*id, line, glyphs.selection_font(sx, sy))),
    );
    if let Some(original) = layer.local_formulas.as_ref().filter(|_| masks.is_empty()) {
        let unchanged = layer
            .blocks
            .items
            .iter()
            .zip(&layer.render.0.blocks)
            .filter_map(|(b, r)| (b.machine == r.text).then_some(b.index));
        super::local_ocr_job::offline::formula::retain_unedited(&mut scene, original, unchanged);
    }
    crate::extension_visual::local_ocr(&scene, layer.blocks.key.source_revision)
}

/// Compute deterministic SHA-256 hex digest of a serialized OCR payload.
pub(super) fn payload_digest(payload: &Value) -> Option<String> {
    let bytes = serde_json::to_vec(payload).ok()?;
    // Keep local row IDs disjoint from a plugin attachment with identical JSON.
    Some(format!(
        "local:{}",
        crate::capture_history::originals::digest(&bytes)
    ))
}

/// Use the same revision/base/digest proof as local review. A scene node name
/// alone must never turn a stale attachment or code card into editable text.
pub(super) fn attachment_layer(
    state: &State,
    row: usize,
    point: crate::viewport::Point,
) -> Result<Option<Layer>> {
    let doc = state.extension_document.borrow();
    let local = super::local_ocr_job::active_inline_payload(state);
    let Some(payload) = local
        .as_ref()
        .map(|(_, p, _)| p)
        .or_else(|| super::pin_egress_ocr::Proof::local_payload(state, &doc))
    else {
        return Ok(None);
    };
    let Some(revision) = doc.revision() else {
        return Ok(None);
    };
    let c = state.canvas.borrow();
    if c.live_pin
        || state.anim_pin.borrow().is_some()
        || state.resolved_display.borrow().is_some()
        || !c.pin_move_ready()
        || c.translation_preparing
        || c.translation.as_ref().is_some_and(|l| l.current(&c, None))
        || !doc.translations.is_empty()
    {
        return Ok(None);
    }
    let Some(digest) = local
        .as_ref()
        .map(|(d, ..)| d.clone())
        .or_else(|| payload_digest(payload))
    else {
        return Ok(None);
    };
    let super::translation_layer::Prepared::Ready(Some(mut layer)) =
        Layer::prepare_local_ocr(&c, &doc, revision, None, &digest, payload)?
    else {
        return Ok(None);
    };
    layer.local_formulas = local.and_then(|(_, _, formulas)| formulas);
    Ok(layer
        .hit(c.viewport, point)
        .is_some_and(|i| layer.blocks.items[i].index == row)
        .then_some(layer))
}

/// History entries reference immutable edit tables, never decoded bitmaps. Keep as many
/// pairs as the editor has commands, and don't reuse keys when the source is replaced.
#[derive(Default)]
pub(super) struct History {
    next: u64,
    entries: VecDeque<(u64, Table, Table)>,
}
impl History {
    pub(super) fn record(&mut self, editor: &mut Editor, before: Table, after: Table) -> bool {
        let id = self.next;
        if !editor.record_pin_change(PinValue::LocalText(id), PinValue::LocalText(id + 1)) {
            return false;
        }
        self.next = id.wrapping_add(2);
        if self.entries.len() == 50 {
            self.entries.pop_front();
        }
        self.entries.push_back((id, before, after));
        true
    }
    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }
    fn lookup(&self, id: u64) -> Option<Table> {
        let (_, a, b) = self
            .entries
            .iter()
            .find(|(base, _, _)| *base == (id & !1))?;
        Some(if id % 2 == 0 { a } else { b }.clone())
    }
}

pub(super) fn saved_layer(canvas: &Canvas, table: &Table) -> Result<Option<Layer>> {
    let Some(image) = canvas.image.as_ref() else {
        return Ok(None);
    };
    let Some(blocks) = table.local_blocks([image.width, image.height]) else {
        return Ok(None);
    };
    let map = Map::new(canvas.editor.raster_base_projection());
    let overrides = table.load(&blocks.key);
    let data = Data::prepare(image, &blocks, map, overrides)?;
    Ok(Some(Layer::new(
        Source::capture(canvas, None),
        Arc::new(blocks),
        data,
        overrides.map(|v| v.mode()).unwrap_or_default(),
    )))
}

pub(super) fn restore_edit(state: &State, id: u64) -> Result<()> {
    let mut doc = state.extension_document.borrow_mut();
    let Some(mut table) = doc.local_history.lookup(id) else {
        return Ok(());
    };
    if let Some(revision) = doc.revision() {
        table.rebase_local(revision);
    }
    let mut canvas = state.canvas.borrow_mut();
    let layer = if let Some(layer) = canvas.translation.as_ref().filter(|l| {
        l.blocks.ocr_only
            && l.current(&canvas, None)
            && table.local_key().is_none_or(|key| *key == l.blocks.key)
            && table
                .local_blocks(
                    canvas
                        .image
                        .as_ref()
                        .map_or([0, 0], |i| [i.width, i.height]),
                )
                .is_none_or(|b| b.items.iter().all(|row| l.blocks.items.contains(row)))
    }) {
        let image = canvas.image.as_ref().expect("bound static image");
        let overrides = table.load(&layer.blocks.key);
        let data = Data::prepare(image, &layer.blocks, layer.render.0.map, overrides)?;
        let mut restored = Layer::new(
            Source::capture(&canvas, None),
            layer.blocks.clone(),
            data,
            overrides.map(|v| v.mode()).unwrap_or_default(),
        );
        restored.local_formulas = layer.local_formulas.clone();
        Some(restored)
    } else {
        saved_layer(&canvas, &table)?
    };
    state.extension_overlay.borrow_mut().bake.revoke();
    doc.translation_changed(table);
    canvas.translation = layer;
    Ok(())
}
