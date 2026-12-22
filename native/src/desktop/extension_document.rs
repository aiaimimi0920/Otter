//! Document attachment/source-revision owner; saves freeze Arc values only, content changes advance revisions, and visibility does not.
use super::translation_overrides::{Table, TranslationOverrides};
use super::{canvas::Canvas, display_frame::Frame, State};
use crate::{
    loom_extension_snapshot::MAX_INTEGER,
    unit_attachment_store::{Stamp as StoreStamp, Store},
};
use serde_json::{value::RawValue, Map, Value};
use std::sync::Arc;
pub(super) struct Owner {
    pub(super) store: Store,
    pub(super) egress_ocr: Option<super::pin_egress_ocr::Proof>,
    pub(super) legacy_text: crate::sticker_extra_text::Legacy,
    pub(super) translations: Table,
    pub(super) local_history: super::local_ocr_inline::History,
    revision: Option<u64>,
    source: Option<Source>,
    identity: Arc<()>,
    translation_identity: Arc<()>,
}
impl Default for Owner {
    fn default() -> Self {
        Self {
            store: Store::default(),
            egress_ocr: None,
            legacy_text: Default::default(),
            translations: Table::default(),
            local_history: Default::default(),
            revision: Some(0),
            source: None,
            identity: Arc::new(()),
            translation_identity: Arc::new(()),
        }
    }
}
#[derive(Clone)]
pub(super) struct Snapshot {
    pub(super) store: Store,
    revision: Option<u64>,
    translations: Option<Arc<TranslationOverrides>>,
}
#[derive(Clone)]
pub(super) struct Stamp {
    store: StoreStamp,
    source: Arc<()>,
    translation: Arc<()>,
}
/// Track only committed content/external provenance; dimensions, opacity, styles, and zoom viewports do not alter recognition sources.
pub(super) struct Source {
    document: crate::editor::DocumentStamp,
    display: Option<Arc<()>>,
    static_image: bool,
}
impl Source {
    pub(super) fn capture(canvas: &Canvas, frame: Option<&Frame>) -> Self {
        Self {
            document: canvas.editor.document_stamp(),
            display: frame.map(|f| f.identity.clone()),
            static_image: frame.is_none() && canvas.image.is_some() && !canvas.live_pin,
        }
    }
    pub(super) fn matches(&self, editor: &crate::editor::Editor, frame: Option<&Frame>) -> bool {
        (if self.static_image {
            self.document.matches_recognition_source(editor)
        } else {
            self.document.matches_content(editor)
        }) && match (&self.display, frame) {
            (None, None) => true,
            (Some(identity), Some(frame)) => Arc::ptr_eq(identity, &frame.identity),
            _ => false,
        }
    }
}
impl Owner {
    pub(super) fn restore_with_translations(
        store: Store,
        propagation: Option<&RawValue>,
        translations: Option<&RawValue>,
    ) -> Self {
        let mut owner = Self::restore(store, propagation);
        owner.translations = Table::restore(
            translations,
            super::translation_blocks::source_key(&owner.store, owner.revision),
            owner.revision,
        );
        owner
    }

    pub(super) fn restore(store: Store, propagation: Option<&RawValue>) -> Self {
        let revision = propagation.map_or(Some(0), |raw| {
            let value: Value = serde_json::from_str(raw.get()).ok()?;
            value
                .as_object()?
                .get("revision")
                .map_or(Some(0), |v| v.as_u64().filter(|v| *v <= MAX_INTEGER))
        });
        Self {
            translations: Table::default(),
            local_history: Default::default(),
            store,
            egress_ocr: None,
            legacy_text: Default::default(),
            revision,
            source: None,
            identity: Arc::new(()),
            translation_identity: Arc::new(()),
        }
    }
    pub(super) fn observe(&mut self, canvas: &Canvas, frame: Option<&Frame>) {
        self.translations
            .retain(super::translation_blocks::source_key(&self.store, self.revision).as_ref());
        // Drafts are not committed sources; do not advance persisted source revisions on every mouse sample.
        if canvas.editor.draft().is_some() {
            return;
        }
        if self
            .source
            .as_ref()
            .is_some_and(|s| s.matches(&canvas.editor, frame))
        {
            return;
        }
        if let Some(source) = &self.source {
            self.revision = self
                .revision
                .and_then(|v| v.checked_add(1))
                .filter(|v| *v <= MAX_INTEGER);
            // Magic eraser and Simplify alter recognition evidence but not text
            // geometry. Keep edits below annotations while invalidating the proof.
            let stable = source.static_image
                && frame.is_none()
                && !canvas.live_pin
                && canvas.image.is_some()
                && source.document.matches_snap_geometry(&canvas.editor);
            if let Some(revision) = self.revision.filter(|_| stable) {
                self.translations.retain(None);
                self.translations.rebase_local(revision);
            } else {
                self.translations.clear();
                self.local_history.clear();
            }
            self.egress_ocr = None;
            self.identity = Arc::new(());
        }
        if self.source.is_none() && frame.is_none() && self.egress_ocr.is_none() {
            self.egress_ocr = super::pin_egress_ocr::Proof::restored(canvas, self);
        }
        self.source = Some(Source::capture(canvas, frame));
    }
    pub(super) fn revision(&self) -> Option<u64> {
        self.revision
    }
    pub(super) fn stamp(&self) -> Stamp {
        Stamp {
            store: self.store.stamp(),
            source: self.identity.clone(),
            translation: self.translation_identity.clone(),
        }
    }
    pub(super) fn translation_changed(&mut self, value: Table) {
        self.translations = value;
        self.translation_identity = Arc::new(());
    }
    pub(super) fn snapshot(&self) -> Snapshot {
        Snapshot {
            store: self.store.clone(),
            revision: self.revision,
            translations: self
                .translations
                .snapshot(super::translation_blocks::source_key(
                    &self.store,
                    self.revision,
                )),
        }
    }
}
impl Stamp {
    pub(super) fn matches(&self, owner: &Owner) -> bool {
        self.same_attachments(owner) && Arc::ptr_eq(&self.translation, &owner.translation_identity)
    }
    pub(super) fn same_attachments(&self, owner: &Owner) -> bool {
        self.store.matches(&owner.store) && Arc::ptr_eq(&self.source, &owner.identity)
    }
}
impl Snapshot {
    pub(super) fn has_source_revision(&self) -> bool {
        self.revision.is_some()
    }
    pub(super) fn write(
        &self,
        fields: &mut Map<String, Value>,
    ) -> Result<(), crate::unit_attachment_store::Error> {
        self.store.write(fields)?;
        TranslationOverrides::write(self.translations.as_deref(), fields)?;
        // Do not replace unknown historical propagation with default objects; corresponding provenance cannot authorize translation views.
        if let Some(revision) = self.revision {
            let propagation = fields
                .entry("stickerEditPropagation")
                .or_insert_with(|| Value::Object(Map::new()));
            // Option<RawValue> treats JSON null as absent; save fills a provenance object using the same semantics.
            if propagation.is_null() {
                *propagation = Value::Object(Map::new());
            }
            let propagation = propagation
                .as_object_mut()
                .ok_or(crate::unit_attachment_store::Error::Invalid)?;
            propagation.insert("revision".into(), revision.into());
        }
        Ok(())
    }
}
pub(super) fn observe(state: &State) {
    state.extension_document.borrow_mut().observe(
        &state.canvas.borrow(),
        state.resolved_display.borrow().as_ref(),
    );
}
