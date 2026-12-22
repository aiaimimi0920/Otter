//! Read bounded text/geometry only after the existing attachment provenance gate succeeds.
use super::translation_overrides::{valid_text, SourceKey};
use crate::{
    extension_visual as visual,
    unit_attachment_store::{Store, Stored},
};
use otter_core::translation_block_layout::{PixelRect, MAX_BLOCKS};
use serde_json::Value;

#[derive(PartialEq, Eq)]
pub(super) struct Block {
    pub(super) index: usize,
    pub(super) rect: PixelRect,
    pub(super) source: String,
    pub(super) machine: String,
    pub(super) lines: usize,
}

#[derive(PartialEq, Eq)]
pub(super) struct Blocks {
    pub(super) key: SourceKey,
    pub(super) items: Vec<Block>,
    pub(super) ocr_only: bool,
}

fn ocr(store: &Store) -> Option<&Stored> {
    store.items().iter().find(|item| {
        let a = &item.attachment;
        a.plugin() == visual::OCR
            && a.type_id() == visual::OCR_RESULT
            && a.schema() == "1"
            && a.id() == "neuro.official/ocr.result"
    })
}

pub(super) fn source_key(store: &Store, revision: Option<u64>) -> Option<SourceKey> {
    Some(SourceKey {
        source_revision: revision?,
        ocr_digest: ocr(store)?.digest.as_deref()?.into(),
    })
}

impl Blocks {
    /// Construct inline-editable blocks directly from standalone offline WinRT OCR results
    /// without requiring a Loom translation plugin attachment.
    pub(super) fn read_local_ocr(
        payload: &Value,
        digest: &str,
        revision: u64,
        size: (u32, u32),
        region: crate::crop_geometry::Rect,
    ) -> Option<Self> {
        let w = payload.get("sourceWidth")?.as_f64()?;
        let h = payload.get("sourceHeight")?.as_f64()?;
        if ![w, h].iter().all(|n| (1.0..=100_000.).contains(n)) {
            return None;
        }
        let sx = region.width / w;
        let sy = region.height / h;
        let raw = payload.get("textBlocks")?.as_array()?;
        let mut items = Vec::new();
        for (index, row) in raw.iter().take(MAX_BLOCKS).enumerate() {
            let x = row.get("left")?.as_f64()?;
            let y = row.get("top")?.as_f64()?;
            let width = row.get("width")?.as_f64()?;
            let height = row.get("height")?.as_f64()?;
            let Some(rect) = PixelRect::clipped(
                [
                    region.x + x * sx,
                    region.y + y * sy,
                    width * sx,
                    height * sy,
                ],
                size,
            ) else {
                continue;
            };
            let Some(text) = row
                .get("text")
                .and_then(Value::as_str)
                .filter(|s| valid_text(s))
            else {
                continue;
            };
            let lines = text.lines().count().max(1);
            items.push(Block {
                index,
                rect,
                source: text.into(),
                machine: text.into(),
                lines,
            });
        }
        (!items.is_empty()).then_some(Self {
            key: SourceKey {
                source_revision: revision,
                ocr_digest: digest.into(),
            },
            items,
            ocr_only: true,
        })
    }

    pub(super) fn read(
        store: &Store,
        revision: u64,
        size: (u32, u32),
        region: crate::crop_geometry::Rect,
    ) -> Option<Self> {
        let key = source_key(store, Some(revision))?;
        let translation = store.items().iter().find(|item| {
            let a = &item.attachment;
            a.plugin() == visual::TRANSLATE
                && a.type_id() == visual::TRANSLATION
                && a.schema() == "1"
                && item.is_visible()
                && visual::source_current(store, item, revision)
        })?;
        let source = ocr(store)?.attachment.payload()?;
        let payload = translation.attachment.payload()?;
        let w = source.get("sourceWidth")?.as_f64()?;
        let h = source.get("sourceHeight")?.as_f64()?;
        if ![w, h].iter().all(|n| (1.0..=100_000.).contains(n)) {
            return None;
        }
        let sx = region.width / w;
        let sy = region.height / h;
        let raw = source.get("textBlocks")?.as_array()?;
        let sources = raw
            .iter()
            .take(MAX_BLOCKS)
            .map(|ocr| {
                let x = ocr.get("left")?.as_f64()?;
                let y = ocr.get("top")?.as_f64()?;
                let width = ocr.get("width")?.as_f64()?;
                let height = ocr.get("height")?.as_f64()?;
                let rect = PixelRect::clipped(
                    [
                        region.x + x * sx,
                        region.y + y * sy,
                        width * sx,
                        height * sy,
                    ],
                    size,
                )?;
                let text = ocr.get("text")?.as_str().filter(|s| valid_text(s))?;
                Some((rect, text))
            })
            .collect::<Vec<_>>();
        let mut keys: Vec<u128> = (0..sources.len())
            .map(|i| match sources[i] {
                Some((r, _)) => {
                    (1u128 << 96) | ((r.y as u128) << 64) | ((r.x as u128) << 32) | (i as u128)
                }
                None => i as u128,
            })
            .collect();
        otter_core::sort::u128s(&mut keys);
        let read_order: Vec<usize> = keys.into_iter().map(|k| k as u32 as usize).collect();
        let mut used = [false; MAX_BLOCKS];
        let mut items = Vec::new();
        if let Some(records) = ["textBlocks", "blocks", "items"]
            .into_iter()
            .find_map(|name| payload.get(name).and_then(Value::as_array))
            .filter(|records| !records.is_empty())
        {
            for (position, row) in records.iter().take(MAX_BLOCKS).enumerate() {
                let machine = text(row).or_else(|| row.as_str().filter(|s| valid_text(s)))?;
                let indices = if let Some(mapping) = row.get("sourceBlockIndices") {
                    if mapping.as_array()?.len() > MAX_BLOCKS {
                        return None;
                    }
                    mapping
                        .as_array()?
                        .iter()
                        .map(|idx| usize::try_from(idx.as_u64()?).ok())
                        .collect::<Option<Vec<_>>>()?
                } else if let Some(id) = row.get("sourceBlockId").and_then(Value::as_str) {
                    vec![raw
                        .iter()
                        .take(MAX_BLOCKS)
                        .position(|v| v.get("id").and_then(Value::as_str) == Some(id))?]
                } else {
                    vec![position]
                };
                if indices.iter().all(|&i| i >= MAX_BLOCKS && i < raw.len()) {
                    continue;
                }
                items.push(block(&sources, &mut used, &indices, machine)?);
            }
        } else {
            let machine = text(payload).or_else(|| {
                let nodes = payload.get("surfaceScene")?.get("nodes")?.as_array()?;
                nodes.iter().take(MAX_BLOCKS).find_map(text)
            })?;
            let lines = machine
                .lines()
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>();
            if lines.len() == sources.len() && !lines.is_empty() {
                for (i, line) in read_order.into_iter().zip(lines) {
                    items.push(block(&sources, &mut used, &[i], line)?);
                }
            } else if !sources.is_empty() && lines.len() == 1 && sources.len() <= 4 {
                items.push(block(&sources, &mut used, &read_order, machine)?);
            } else {
                return None;
            }
        }
        (!items.is_empty()).then_some(Self {
            key,
            items,
            ocr_only: false,
        })
    }
}

fn block(
    source: &[Option<(PixelRect, &str)>],
    used: &mut [bool; MAX_BLOCKS],
    map: &[usize],
    machine: &str,
) -> Option<Block> {
    let index = *map.iter().min()?;
    let mut rect = source.get(index).copied().flatten()?.0;
    let mut original = String::new();
    for &i in map {
        let (bounds, text) = source.get(i).copied().flatten()?;
        if std::mem::replace(used.get_mut(i)?, true) {
            return None;
        }
        if !original.is_empty() {
            original.push('\n');
        }
        original.push_str(text);
        if !valid_text(&original) {
            return None;
        }
        rect = rect.union(bounds);
    }
    let lines = original.lines().count().max(map.len());
    Some(Block {
        index,
        rect,
        source: original,
        machine: machine.into(),
        lines,
    })
}

fn text(value: &Value) -> Option<&str> {
    ["translatedText", "text", "content"]
        .into_iter()
        .find_map(|name| value.get(name)?.as_str().filter(|value| valid_text(value)))
}
