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

/// Compute deterministic SHA-256 hex digest of a serialized OCR payload.
pub(super) fn payload_digest(payload: &Value) -> Option<String> {
    let bytes = serde_json::to_vec(payload).ok()?;
    // Keep local row IDs disjoint from a plugin attachment with identical JSON.
    Some(format!(
        "local:{}",
        crate::capture_history::originals::digest(&bytes)
    ))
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
        Some(Layer::new(
            Source::capture(&canvas, None),
            layer.blocks.clone(),
            data,
            overrides.map(|v| v.mode()).unwrap_or_default(),
        ))
    } else {
        saved_layer(&canvas, &table)?
    };
    state.extension_overlay.borrow_mut().bake.revoke();
    doc.translation_changed(table);
    canvas.translation = layer;
    Ok(())
}
