//! Workspace companion table: only admitted OCR provenance may read or mutate overrides.
use otter_core::translation_block_layout::{MAX_BLOCKS, MAX_TEXT_CHARS};
use serde::Serialize;
use serde_json::{value::RawValue, Map, Value};
use std::{collections::BTreeMap, sync::Arc};

const FIELD: &str = "translationUserEdits";
pub(super) const MAX_SAVED_BYTES: usize = 2 * 1024 * 1024;
const UNDO_STEPS: usize = 32;

// Only edited rows survive a restart. Never persist recognition results, codes, or
// clipboard proof in an edit record. Rectangles are in original image pixels.
type LocalRows = BTreeMap<usize, ([u32; 4], String)>;
type LocalEdit = ([u32; 2], LocalRows);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Mode {
    #[default]
    Inpaint,
    FrostedOverlay,
}
otter_core::impl_json_enum! {
    for Mode { "inpaint" => Inpaint, "frostedOverlay" => FrostedOverlay }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SourceKey {
    pub(super) source_revision: u64,
    pub(super) ocr_digest: String,
}
otter_core::impl_json_object! {
    for SourceKey (deny_unknown) {
        req "sourceRevision" => source_revision: u64,
        req "ocrDigest" => ocr_digest: String,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TranslationOverrides {
    source: SourceKey,
    mode: Mode,
    edits: BTreeMap<usize, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    local: Option<LocalEdit>,
    #[serde(skip)]
    undo_stack: Vec<(usize, Option<String>)>,
}
otter_core::impl_json_object! {
    for TranslationOverrides (deny_unknown) {
        req "source" => source: SourceKey,
        req "mode" => mode: Mode,
        req "edits" => edits: BTreeMap<usize, String>,
        def "local" => local: Option<LocalEdit>,
    }
    skip { undo_stack }
}

#[derive(Clone, Default)]
pub(super) struct Table(Option<Arc<TranslationOverrides>>);

impl Table {
    pub(super) fn restore(
        raw: Option<&RawValue>,
        source: Option<SourceKey>,
        revision: Option<u64>,
    ) -> Self {
        let value =
            raw.filter(|r| r.get().len() <= MAX_SAVED_BYTES)
                .and_then(|r| serde_json::from_str::<TranslationOverrides>(r.get()).ok())
                .filter(|r| {
                    r.valid()
                        && match &r.local {
                            None => Some(&r.source) == source.as_ref(),
                            Some(([w, h], rows)) => {
                                Some(r.source.source_revision) == revision
                                    && r.source.ocr_digest.strip_prefix("local:").is_some_and(
                                        crate::capture_history::originals::valid_digest,
                                    )
                                    && (1..=100_000).contains(w)
                                    && (1..=100_000).contains(h)
                                    && rows.keys().eq(r.edits.keys())
                                    && rows.values().all(|([x, y, rw, rh], text)| {
                                        *rw > 0
                                            && *rh > 0
                                            && x.checked_add(*rw).is_some_and(|v| v <= *w)
                                            && y.checked_add(*rh).is_some_and(|v| v <= *h)
                                            && valid_text(text)
                                    })
                            }
                        }
                });
        Self(value.map(Arc::new))
    }

    pub(super) fn bind_local(
        &mut self,
        blocks: &super::translation_blocks::Blocks,
        size: [u32; 2],
    ) -> bool {
        let record = self.for_source(&blocks.key);
        let rows: LocalRows = blocks
            .items
            .iter()
            .filter(|b| record.edits.contains_key(&b.index))
            .map(|b| {
                let r = b.rect;
                (
                    b.index,
                    (
                        [r.x as u32, r.y as u32, r.width as u32, r.height as u32],
                        b.source.clone(),
                    ),
                )
            })
            .collect();
        if !rows.keys().eq(record.edits.keys()) {
            return false;
        }
        record.local = Some((size, rows));
        serde_json::to_vec(record).is_ok_and(|b| b.len() <= MAX_SAVED_BYTES)
    }

    // Only user-authored overlays may follow a stable base through a visual edit.
    // Never rebase plugin provenance or OCR evidence.
    pub(super) fn rebase_local(&mut self, revision: u64) {
        if let Some(record) = self
            .0
            .as_mut()
            .filter(|r| r.local.is_some() && r.source.source_revision != revision)
        {
            Arc::make_mut(record).source.source_revision = revision;
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub(super) fn has_local_edits(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|r| r.local.is_some() && !r.edits.is_empty())
    }

    pub(super) fn history_edits(&self) -> Option<Self> {
        self.has_local_edits().then(|| self.clone())
    }

    /// The sidecar starts a new pin, with no extension attachments and revision zero.
    pub(super) fn history_fields(mut self) -> Result<Box<RawValue>, String> {
        self.rebase_local(0);
        let mut fields = Map::new();
        TranslationOverrides::write(self.0.as_deref(), &mut fields)
            .map_err(|_| "Invalid local text edits")?;
        serde_json::value::to_raw_value(&fields).map_err(|e| e.to_string())
    }

    pub(super) fn from_history(bytes: &[u8], size: [u32; 2]) -> Result<Option<Self>, String> {
        let fields: BTreeMap<String, &RawValue> =
            serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let Some(raw) = fields.get(FIELD) else {
            return Ok(None);
        };
        let table = Self::restore(Some(raw), None, Some(0));
        if table.local_blocks(size).is_none() {
            return Err("Invalid local history text layer".into());
        }
        Ok(Some(table))
    }

    pub(super) fn local_key(&self) -> Option<&SourceKey> {
        self.0
            .as_ref()
            .filter(|r| r.local.is_some())
            .map(|r| &r.source)
    }

    pub(super) fn local_blocks(&self, size: [u32; 2]) -> Option<super::translation_blocks::Blocks> {
        use super::translation_blocks::{Block, Blocks};
        use otter_core::translation_block_layout::PixelRect;
        let record = self.0.as_ref()?;
        let (saved, rows) = record.local.as_ref()?;
        if *saved != size || rows.is_empty() {
            return None;
        }
        let items = rows
            .iter()
            .map(|(&index, ([x, y, w, h], text))| Block {
                index,
                rect: PixelRect {
                    x: *x as usize,
                    y: *y as usize,
                    width: *w as usize,
                    height: *h as usize,
                },
                source: text.clone(),
                machine: text.clone(),
                lines: text.lines().count().max(1),
            })
            .collect();
        Some(Blocks {
            key: record.source.clone(),
            items,
            ocr_only: true,
        })
    }

    pub(super) fn load(&self, source: &SourceKey) -> Option<&TranslationOverrides> {
        self.0.as_deref().filter(|value| &value.source == source)
    }

    pub(super) fn clear(&mut self) {
        self.0 = None;
    }

    pub(super) fn retain(&mut self, current: Option<&SourceKey>) {
        if self
            .0
            .as_ref()
            .is_some_and(|r| r.local.is_none() && Some(&r.source) != current)
        {
            self.clear();
        }
    }

    pub(super) fn snapshot(&self, source: Option<SourceKey>) -> Option<Arc<TranslationOverrides>> {
        self.0
            .as_ref()
            .filter(|r| r.local.is_some() || Some(&r.source) == source.as_ref())
            .cloned()
    }

    fn for_source(&mut self, source: &SourceKey) -> &mut TranslationOverrides {
        if self.load(source).is_none() {
            self.0 = Some(Arc::new(TranslationOverrides {
                source: source.clone(),
                mode: Mode::default(),
                edits: BTreeMap::new(),
                local: None,
                undo_stack: Vec::new(),
            }));
        }
        Arc::make_mut(self.0.as_mut().expect("translation source is bound"))
    }

    pub(super) fn change(
        &mut self,
        source: &SourceKey,
        index: usize,
        edit: Option<String>,
    ) -> bool {
        if index >= MAX_BLOCKS || edit.as_deref().is_some_and(|s| !valid_text(s)) {
            return false;
        }
        let before = self.load(source).and_then(|r| r.edits.get(&index));
        if before == edit.as_ref() {
            return false;
        }
        let record = self.for_source(source);
        let previous = record.replace(index, edit);
        if record.undo_stack.len() == UNDO_STEPS {
            record.undo_stack.remove(0);
        }
        record.undo_stack.push((index, previous));
        true
    }

    pub(super) fn undo(&mut self, source: &SourceKey) -> bool {
        if self.load(source).is_none_or(|r| r.undo_stack.is_empty()) {
            return false;
        }
        let record = self.for_source(source);
        let (index, previous) = record.undo_stack.pop().expect("checked undo entry");
        record.replace(index, previous);
        true
    }

    pub(super) fn toggle_mode(&mut self, source: &SourceKey) {
        let record = self.for_source(source);
        record.mode = match record.mode {
            Mode::Inpaint => Mode::FrostedOverlay,
            Mode::FrostedOverlay => Mode::Inpaint,
        };
    }
}

impl TranslationOverrides {
    pub(super) fn write(
        record: Option<&Self>,
        fields: &mut Map<String, Value>,
    ) -> Result<(), crate::unit_attachment_store::Error> {
        if let Some(record) = record.filter(|r| !r.edits.is_empty() || r.mode != Mode::default()) {
            fields.insert(
                FIELD.into(),
                serde_json::to_value(record)
                    .map_err(|_| crate::unit_attachment_store::Error::Invalid)?,
            );
        } else {
            fields.remove(FIELD);
        }
        Ok(())
    }

    pub(super) fn edit(&self, index: usize) -> Option<&str> {
        self.edits.get(&index).map(String::as_str)
    }

    pub(super) fn mode(&self) -> Mode {
        self.mode
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    fn valid(&self) -> bool {
        self.edits
            .iter()
            .all(|(i, s)| *i < MAX_BLOCKS && valid_text(s))
    }

    fn replace(&mut self, index: usize, value: Option<String>) -> Option<String> {
        match value {
            Some(value) => self.edits.insert(index, value),
            None => self.edits.remove(&index),
        }
    }
}

pub(super) fn valid_text(value: &str) -> bool {
    value.chars().take(MAX_TEXT_CHARS + 1).count() <= MAX_TEXT_CHARS
        && !value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}
