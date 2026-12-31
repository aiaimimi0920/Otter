//! Baseline commands/when context for fixed OCR/translation entries; project metadata only, without reading images/opaque payloads.
use super::State;
use crate::{extension_when, loom_extension_snapshot::Snapshot};
pub(super) const OCR: &str = "neuro.official/ocr.recognize-selected-unit";
pub(super) const FORMULA_SELECTION: &str =
    "neuro.official/ocr-structured.recognize-formula-selection";
pub(super) const FORMULA_SCAN: &str = "neuro.official/ocr-structured.recognize-formulas";
pub(super) const TRANSLATE: &str = "neuro.official/text-translation.translate";
pub(super) const OCR_OVERLAY: &str = "neuro.official/ocr.toggle-overlay";
pub(super) const TRANSLATION_OVERLAY: &str = "neuro.official/text-translation.toggle-overlay";

pub(super) fn sticker_context() -> extension_when::Context<'static> {
    extension_when::Context {
        kind: Some(extension_when::UnitKind::Sticker),
        has_image: true,
        attachment_types: &[],
    }
}

pub(super) fn offered(catalog: &Snapshot, id: &str) -> bool {
    catalog
        .command(id, &sticker_context())
        .is_some_and(|cmd| cmd.permissions().is_some())
}

// The device session is independent. A command is not proof of working inference.
#[cfg(test)]
pub(super) fn local_status(catalog: Option<&Snapshot>) -> (&'static str, &'static str) {
    let Some(catalog) = catalog else {
        return ("pin-local-bridge-help", "pin-local-bridge");
    };
    match (offered(catalog, OCR), offered(catalog, TRANSLATE)) {
        (true, true) => ("pin-local-both-help", "pin-local-both"),
        (true, false) => ("pin-local-ocr-help", "pin-local-ocr"),
        (false, true) => ("pin-local-translation-help", "pin-local-translation"),
        (false, false) => ("pin-local-none-help", "pin-local-none"),
    }
}
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Context {
    art: bool,
    image: bool,
    types: Vec<String>,
}
impl Context {
    pub(super) fn capture(state: &State) -> Self {
        Self {
            art: state.is_art(),
            image: state.resolved_display.borrow().is_some()
                || state.canvas.borrow().image.is_some(),
            types: state
                .extension_document
                .borrow()
                .store
                .items()
                .iter()
                .map(|i| i.attachment.type_id().into())
                .collect(),
        }
    }
    pub(super) fn with<T>(&self, f: impl FnOnce(&extension_when::Context<'_>) -> T) -> T {
        let types: Vec<_> = self.types.iter().map(String::as_str).collect();
        f(&extension_when::Context {
            kind: Some(if self.art {
                extension_when::UnitKind::Art
            } else {
                extension_when::UnitKind::Sticker
            }),
            has_image: self.image,
            attachment_types: &types,
        })
    }
}
pub(super) fn command(catalog: &Snapshot, context: &Context, translation: bool) -> Option<String> {
    let candidates: &[&str] = if translation {
        &[
            TRANSLATION_OVERLAY,
            "neuro.official/text-translation.toggle",
            TRANSLATE,
        ]
    } else {
        &[OCR_OVERLAY, OCR]
    };
    context.with(|context| {
        candidates
            .iter()
            .find(|id| {
                catalog
                    .command(id, context)
                    .is_some_and(|c| c.permissions().is_some())
            })
            .map(|s| (*s).into())
    })
}
