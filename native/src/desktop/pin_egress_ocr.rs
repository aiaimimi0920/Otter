//! OCR can accompany a snapshot only with in-process evidence of a clean source.
use super::{display_snapshot, extension_document, Canvas, State};
use crate::{extension_visual, pixels::Storage, unit_attachment_store::Stored};
use otter_core::mcp_context_policy::MAX_OCR;
use std::sync::{Arc, Weak};

pub(super) struct Proof {
    pristine: bool,
    stamp: display_snapshot::Stamp,
    base: Weak<Storage>,
    revision: u64,
    attachment_revision: u64,
    digest: Arc<str>,
}

fn clean_source(state: &State, c: &Canvas) -> bool {
    // The legacy OCR command may recognize a base image. Never expose its
    // text when any edit, layer, crop, flip, spotlight, wipe, or un-adopted
    // display transform could hide, move, or alter original pixels.
    !c.editor.has_edit_state()
        && c.editor.crop_view().is_none()
        && c.editor.annotation_frame().is_none()
        && !c.editor.has_spotlight()
        && c.editor.mirror_state() == Default::default()
        && !c.editor.layers().is_some_and(|l| l.annotations.is_some())
        && !c.crop_mode
        && c.minified.is_none()
        && !c.live_pin
        && c.translation.is_none()
        && c.normal_opacity == 1.0
        && state.resolved_display.borrow().is_none()
        && state.pending_adoption.borrow().is_none()
        && display_snapshot::settled(c)
}

pub(super) fn valid_ocr_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= MAX_OCR
        && !text.chars().any(|c| {
            (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

fn item(document: &extension_document::Owner) -> Option<&Stored> {
    document.store.items().iter().find(|v| {
        let a = &v.attachment;
        a.plugin() == extension_visual::OCR
            && a.type_id() == extension_visual::OCR_RESULT
            && a.id() == "neuro.official/ocr.result"
            && a.schema() == "1"
    })
}

impl Proof {
    // An initial persisted source may seed local geometry only, never text
    // egress. Do not rebind a stale attachment when a later source changes.
    pub(super) fn restored(c: &Canvas, doc: &extension_document::Owner) -> Option<Self> {
        let ocr = item(doc)?;
        let revision = doc.revision()?;
        let data = ocr.attachment.payload()?;
        let bound = match data.get("sourceRevision") {
            Some(value) => value.as_u64() == Some(revision),
            None => revision == 0,
        };
        if !bound
            || c.live_pin
            || c.editor.crop_view().is_some()
            || c.editor.mirror_state() != Default::default()
            || c.editor.has_spotlight()
        {
            return None;
        }
        Some(Self {
            pristine: false,
            stamp: display_snapshot::Stamp::geometry(c),
            base: c.image.as_ref()?.pixels.downgrade(),
            revision,
            attachment_revision: ocr.attachment.revision(),
            digest: ocr.digest.clone()?,
        })
    }

    pub(super) fn capture(
        state: &State,
        document: &extension_document::Owner,
        revision: u64,
    ) -> Option<Self> {
        let c = state.canvas.borrow();
        if document.revision() != Some(revision)
            || c.editor.mirror_state() != Default::default()
            || c.editor.crop_view().is_some()
            || c.editor.has_spotlight()
        {
            return None;
        }
        let base = c.image.as_ref()?.pixels.downgrade();
        let ocr = item(document)?;
        Some(Self {
            pristine: clean_source(state, &c),
            stamp: display_snapshot::Stamp::geometry(&c),
            base,
            revision,
            attachment_revision: ocr.attachment.revision(),
            digest: ocr.digest.clone()?,
        })
    }

    /// Local review also needs line geometry. Both consumers must use the same
    /// attachment and prove that it describes the unmodified pixels on screen.
    pub(super) fn fresh_payload<'a>(
        state: &State,
        document: &'a extension_document::Owner,
    ) -> Option<&'a serde_json::Value> {
        let proof = document.egress_ocr.as_ref()?;
        let c = state.canvas.borrow();
        if !proof.pristine
            || !clean_source(state, &c)
            || !c
                .image
                .as_ref()
                .is_some_and(|im| proof.base.ptr_eq(&im.pixels.downgrade()))
        {
            return None;
        }
        let ocr = item(document)?;
        if document.revision() != Some(proof.revision)
            || ocr.attachment.revision() != proof.attachment_revision
            || ocr.digest.as_ref()? != &proof.digest
            || !proof.stamp.matches(&c, None)
        {
            return None;
        }
        ocr.attachment.payload()
    }

    // Recognition revisions ignore ordinary vector ink; export proof does not.
    pub(super) fn local_payload<'a>(
        state: &State,
        doc: &'a extension_document::Owner,
    ) -> Option<&'a serde_json::Value> {
        let proof = doc.egress_ocr.as_ref()?;
        let c = state.canvas.borrow();
        let ocr = item(doc)?;
        if !proof.base.ptr_eq(&c.image.as_ref()?.pixels.downgrade())
            || doc.revision() != Some(proof.revision)
            || ocr.attachment.revision() != proof.attachment_revision
            || ocr.digest.as_ref()? != &proof.digest
        {
            return None;
        }
        ocr.attachment.payload()
    }

    pub(super) fn text(state: &State) -> Option<zeroize::Zeroizing<String>> {
        let document = state.extension_document.borrow();
        let text = Self::fresh_payload(state, &document)?
            .get("fullText")?
            .as_str()?;
        valid_ocr_text(text).then(|| zeroize::Zeroizing::new(text.to_owned()))
    }
}
