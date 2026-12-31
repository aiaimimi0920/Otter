//! Pin OCR text is reusable only for its exact source; a copyable result need not have hit boxes.
use super::*;
use std::cell::Ref;

impl TextCache {
    pub(super) fn full_text(&self) -> Option<&str> {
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

pub(super) struct Update {
    pub(super) sync_overlay: bool,
}

pub(super) fn install(
    state: &State,
    stamp: DocumentStamp,
    evidence: &Evidence,
    payload: &Value,
    scene: Value,
    snap: Option<SnapGeometry>,
    codes: Vec<otter_core::native_ocr_codes::DecodedCode>,
    source_size: [u32; 2],
) -> Update {
    let previous = overlay_token(state).is_some();
    let transcript = payload
        .get("fullText")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    // A math-only crop may have no Windows transcript. Admit the verified
    // selection, not a synthetic text attachment for copy, edits or masking.
    let text = (transcript
        || scene["children"].as_array().is_some_and(|nodes| {
            nodes.iter().any(|node| {
                node["children"][0]["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("ocr-formula-local-"))
            })
        }))
    .then(|| {
        let mut text = TextCache {
            evidence: evidence.clone(),
            payload: payload.clone(),
            digest: crate::desktop::local_ocr_inline::payload_digest(payload).unwrap_or_default(),
            scene,
            codes,
            source_size,
            visible: false,
            generation: next_generation(),
        };
        text.visible = text.has_targets();
        text
    });
    let visible = text.as_ref().is_some_and(|t| t.visible);
    *state.local_ocr.borrow_mut() = Some(Cached { stamp, text, snap });
    Update {
        sync_overlay: previous || visible,
    }
}

#[test]
fn offline_ocr_formula_without_transcript_mounts_only_a_selection() {
    let (width, height) = (64u32, 32u32);
    let mut pixels = vec![255; (width * height * 4) as usize];
    let a = [
        ".####.", "#...##", "....##", ".#####", "##..##", "##..##", ".###.#",
    ];
    let equal = ["###########", "...........", "...........", "###########"];
    for (left, top, rows) in [(9, 10, &a[..]), (21, 12, &equal[..]), (38, 10, &a[..])] {
        for (dy, row) in rows.iter().enumerate() {
            for (dx, byte) in row.bytes().enumerate() {
                if byte == b'#' {
                    let i = ((top + dy) * width as usize + left + dx) * 4;
                    pixels[i..i + 3].fill(0);
                }
            }
        }
    }
    let mut doc = OcrDocument {
        source_width: width,
        source_height: height,
        full_text: String::new(),
        lines: vec![],
    };
    let scene = super::offline::formula::selection_scene(&doc, &pixels);
    assert_eq!(
        scene["children"][0]["children"][0]["props"]["text"],
        "a = a"
    );
    let state = State::new(
        Some(crate::image_decode::Image {
            width,
            height,
            pixels: pixels.into(),
        }),
        true,
    )
    .unwrap();
    let (_, evidence) = Source::capture_document(&state).unwrap();
    let payload = combined_payload(&mut doc, &[]);
    let stamp = state.canvas.borrow().editor.document_stamp();
    assert!(
        install(
            &state,
            stamp,
            &evidence,
            &payload,
            scene,
            None,
            vec![],
            [width, height]
        )
        .sync_overlay
    );
    assert!(visible_visual(&state).is_some());
    assert!(cached_payload(&state).is_none());
    assert!(cached_full_text(&state).is_none());
    assert!(active_inline_payload(&state).is_none());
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
    let scene = otter_core::native_ocr_scene::build_surface_scene(&doc, &image.pixels);
    let payload = combined_payload(&mut doc, codes);
    install(
        state,
        state.canvas.borrow().editor.document_stamp(),
        &evidence,
        &payload,
        scene,
        None,
        codes.to_vec(),
        [image.width, image.height],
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
        assert!(overlay_token(&state).is_none(), "{text:?}");
    }
}
