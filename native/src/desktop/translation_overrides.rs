//! Workspace companion table: only admitted OCR provenance may read or mutate overrides.
use otter_core::translation_block_layout::{MAX_BLOCKS, MAX_TEXT_CHARS};
use serde::Serialize;
use serde_json::{value::RawValue, Map, Value};
use std::{collections::BTreeMap, sync::Arc};

const FIELD: &str = "translationUserEdits";
pub(super) const MAX_SAVED_BYTES: usize = 2 * 1024 * 1024;
const UNDO_STEPS: usize = 32;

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
    #[serde(skip)]
    undo_stack: Vec<(usize, Option<String>)>,
}
otter_core::impl_json_object! {
    for TranslationOverrides (deny_unknown) {
        req "source" => source: SourceKey,
        req "mode" => mode: Mode,
        req "edits" => edits: BTreeMap<usize, String>,
    }
    skip { undo_stack }
}

#[derive(Clone, Default)]
pub(super) struct Table(Option<Arc<TranslationOverrides>>);

impl Table {
    pub(super) fn restore(raw: Option<&RawValue>, source: Option<SourceKey>) -> Self {
        let value = raw
            .filter(|r| r.get().len() <= MAX_SAVED_BYTES)
            .and_then(|r| serde_json::from_str::<TranslationOverrides>(r.get()).ok())
            .filter(|r| Some(&r.source) == source.as_ref() && r.valid());
        Self(value.map(Arc::new))
    }

    pub(super) fn load(&self, source: &SourceKey) -> Option<&TranslationOverrides> {
        self.0.as_deref().filter(|value| &value.source == source)
    }

    pub(super) fn clear(&mut self) {
        self.0 = None;
    }

    pub(super) fn retain(&mut self, current: Option<&SourceKey>) {
        if self.0.as_ref().is_some_and(|r| Some(&r.source) != current) {
            self.clear();
        }
    }

    pub(super) fn snapshot(&self, source: Option<SourceKey>) -> Option<Arc<TranslationOverrides>> {
        self.0
            .as_ref()
            .filter(|r| Some(&r.source) == source.as_ref())
            .cloned()
    }

    fn for_source(&mut self, source: &SourceKey) -> &mut TranslationOverrides {
        if self.load(source).is_none() {
            self.0 = Some(Arc::new(TranslationOverrides {
                source: source.clone(),
                mode: Mode::default(),
                edits: BTreeMap::new(),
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
