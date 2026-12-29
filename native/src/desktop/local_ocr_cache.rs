//! Pin OCR text is reusable only for its exact source; a copyable result need not have hit boxes.
use super::*;
use std::cell::Ref;

impl TextCache {
    fn full_text(&self) -> Option<&str> {
        self.payload
            .get("fullText")?
            .as_str()
            .filter(|s| !s.trim().is_empty())
    }

    fn has_targets(&self) -> bool {
        self.scene
            .get("children")
            .and_then(Value::as_array)
            .is_some_and(|items| !items.is_empty())
    }
}

// Share the same freshness check with masking and export. Sidebar refresh only needs a token;
// don't clone a payload (possibly thousands of OCR boxes) until a consumer requests one.
pub(super) fn current<'a>(state: &'a State, editor: &Editor) -> Option<Ref<'a, TextCache>> {
    Ref::filter_map(state.local_ocr.borrow(), |cache| {
        let entry = cache.as_ref()?;
        if !entry.stamp.matches_recognition_source(editor) {
            return None;
        }
        entry.text.as_ref().filter(|t| t.evidence.current(state))
    })
    .ok()
}

pub(in crate::desktop) fn copy_generation(state: &State) -> Option<u64> {
    let text = current(state, &state.canvas.borrow().editor)?;
    text.full_text().map(|_| text.generation)
}

pub(in crate::desktop) fn cached_full_text(state: &State) -> Option<String> {
    let text = current(state, &state.canvas.borrow().editor)?;
    text.full_text().map(str::to_owned)
}

pub(super) fn toggle_cached(state: &State) -> bool {
    let mut cache = state.local_ocr.borrow_mut();
    let Some(entry) = cache.as_mut() else {
        return false;
    };
    if !entry
        .stamp
        .matches_recognition_source(&state.canvas.borrow().editor)
    {
        return false;
    }
    let Some(text) = entry
        .text
        .as_mut()
        .filter(|t| t.has_targets() && t.evidence.current(state))
    else {
        // Retry recognition rather than switching an empty or unlocated layer on and off.
        return false;
    };
    text.visible = !text.visible;
    text.generation = next_generation();
    true
}

pub(super) struct Update {
    pub(super) visible: bool,
    pub(super) sync_overlay: bool,
}

pub(super) fn install(
    state: &State,
    stamp: DocumentStamp,
    evidence: &Evidence,
    payload: &Value,
    scene: Value,
    snap: Option<SnapGeometry>,
    show: bool,
) -> Update {
    let previous = overlay_token(state).is_some();
    let text = payload
        .get("fullText")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|_| {
            let mut text = TextCache {
                evidence: evidence.clone(),
                payload: payload.clone(),
                digest: crate::desktop::local_ocr_inline::payload_digest(payload)
                    .unwrap_or_default(),
                scene,
                visible: false,
                generation: next_generation(),
            };
            text.visible = (show || previous) && text.has_targets();
            text
        });
    let visible = text.as_ref().is_some_and(|t| t.visible);
    *state.local_ocr.borrow_mut() = Some(Cached { stamp, text, snap });
    Update {
        visible,
        sync_overlay: previous || visible,
    }
}

#[cfg(test)]
pub(in crate::desktop) fn seed_for_test(
    state: &State,
    text: &str,
    codes: &[otter_core::native_ocr_codes::DecodedCode],
) {
    let (_, evidence) = Source::capture_document(state).unwrap();
    let image = state.canvas.borrow().image.clone().unwrap();
    let mut doc = OcrDocument {
        source_width: image.width,
        source_height: image.height,
        full_text: text.into(),
        lines: Vec::new(),
    };
    let mut scene = otter_core::native_ocr_scene::build_surface_scene(&doc, &image.pixels);
    otter_core::native_ocr_codes::append_codes_to_surface_scene(
        &mut scene,
        image.width,
        image.height,
        codes,
    );
    let payload = combined_payload(&mut doc, codes);
    install(
        state,
        state.canvas.borrow().editor.document_stamp(),
        &evidence,
        &payload,
        scene,
        None,
        false,
    );
}

#[test]
fn empty_and_unlocated_results_allow_recognition_retry_without_toggling_a_blank_overlay() {
    let state = State::new(
        Some(crate::image_decode::Image {
            width: 64,
            height: 64,
            pixels: vec![255; 64 * 64 * 4].into(),
        }),
        true,
    )
    .unwrap();
    for (text, expected) in [("  recognized  ", Some("  recognized  ")), (" \n ", None)] {
        seed_for_test(&state, text, &[]);
        assert_eq!(cached_full_text(&state).as_deref(), expected, "{text:?}");
        assert_eq!(
            copy_generation(&state).is_some(),
            expected.is_some(),
            "{text:?}"
        );
        assert_eq!(
            cached_payload(&state).is_some(),
            expected.is_some(),
            "{text:?}"
        );
        assert!(!toggle_cached(&state), "{text:?}");
        assert!(overlay_token(&state).is_none(), "{text:?}");
    }
}
