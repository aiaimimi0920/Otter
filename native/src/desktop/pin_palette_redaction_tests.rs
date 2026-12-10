//! Verify the actual flattened worker, spotlight and card cannot recover a covered source color.
use super::*;
use crate::{desktop::State, editor::Tool, stroke_style::Color, viewport::Point};

fn pin(secret: [u8; 4]) -> State {
    let mut image = [0, 192, 0, 255].repeat(64 * 64);
    for y in 18..46 {
        for x in 18..46 {
            let i = (64 * y + x) * 4;
            image[i..i + 4].copy_from_slice(&secret);
        }
    }
    State::new(
        Some(Image {
            width: 64,
            height: 64,
            pixels: image.into(),
        }),
        true,
    )
    .unwrap()
}

fn start_redact(state: &State) {
    let mut c = state.canvas.borrow_mut();
    assert!(c.select_solid_redact());
    let style = c
        .editor
        .style()
        .with_solid_mask(Some(Color(0, 0, 0)))
        .with_width(36.)
        .unwrap();
    c.editor.set_style(style);
    c.editor
        .begin(Tool::Mosaic, Point { x: 17., y: 32. })
        .unwrap();
    c.editor.extend(Point { x: 47., y: 32. }).unwrap();
}

#[test]
fn pin_palette_redaction_removes_hidden_color_from_swatches_spotlight_and_card() {
    let run = |secret| {
        let state = pin(secret);
        start_redact(&state);
        assert!(Source::capture(&state).is_none());
        assert!(state.canvas.borrow_mut().editor.commit());
        let (snapshot, evidence) = Source::capture(&state).expect("committed snapshot");
        let stop = AtomicBool::new(false);
        let composed = snapshot.compose(&stop).unwrap();
        let center = (64 * 32 + 32) * 4;
        assert_eq!(&composed.pixels[center..center + 4], &[0, 0, 0, 255]);
        let mut ready = None;
        let Prepared::Palette(Some(Labels(labels, width, height))) =
            prepare(snapshot, &stop, |out| ready = Some(out)).unwrap()
        else {
            panic!("expected a palette and its spotlight labels");
        };
        let ready = ready.unwrap();
        let swatches = ready.palette.swatches;
        assert!(swatches.iter().any(|swatch| swatch.rgb == [0, 0, 0]));
        assert!(swatches.iter().all(|swatch| swatch.rgb != [255, 0, 0]));
        let card = ready.card.unwrap();
        assert!(!card.pixels.chunks_exact(4).any(|p| p == [0, 0, 255, 255]));
        for i in 0..swatches.len() {
            let mask = pin_palette_spotlight::build(&labels, width, height, i, &stop).unwrap();
            assert!(mask
                .pixels
                .chunks_exact(4)
                .all(|p| p == [0, 0, 0, 0] || p == [16, 4, 1, 179]));
        }
        assert!(evidence.current(&state));
        assert!(state.canvas.borrow_mut().editor.undo());
        assert!(
            !evidence.current(&state),
            "old output cannot survive an edit"
        );
        (swatches, labels, card.pixels)
    };
    assert_eq!(run([0, 0, 255, 255]), run([255, 0, 0, 255]));
}

#[test]
fn pin_palette_admission_rejects_preview_crop_and_displaced_pixels() {
    let state = pin([0, 0, 255, 255]);
    let (_, original) = Source::capture(&state).unwrap();
    start_redact(&state);
    assert!(!original.current(&state));
    assert!(Source::capture(&state).is_none());
    assert!(state.canvas.borrow_mut().editor.commit());
    let (_, redacted) = Source::capture(&state).unwrap();
    {
        let mut c = state.canvas.borrow_mut();
        c.editor
            .crop_to(crate::crop_geometry::Rect {
                x: 12.25,
                y: 11.5,
                width: 33.25,
                height: 24.5,
            })
            .unwrap();
    }
    assert!(!redacted.current(&state));
    let (cropped, after) = Source::capture(&state).unwrap();
    assert_eq!(cropped.bounds, [12.25, 11.5, 33.25, 24.5]);
    let flattened = cropped.compose(&AtomicBool::new(false)).unwrap();
    assert_eq!((flattened.width, flattened.height), (33, 25));
    state.canvas.borrow_mut().image.as_mut().unwrap().pixels =
        [0, 0, 255, 255].repeat(64 * 64).into();
    assert!(
        !after.current(&state),
        "even a replacement without a document revision invalidates the snapshot"
    );
}

#[cfg(any(not(feature = "scoped-tests"), feature = "test-loom"))]
#[test]
fn pin_palette_rejects_translation_peek_and_retires_edited_translation() {
    use crate::desktop::{
        translation_inline_edit_preserves_ocr_digest_and_persists_tests as fixture,
        workspace_window_fixture::with_private_input_desktop,
    };
    with_private_input_desktop(|| unsafe {
        let _com = crate::desktop::Apartment::new().unwrap();
        let doc = fixture::pin(false, false);
        let (snapshot, original) = Source::capture(&doc.state).unwrap();
        let stop = AtomicBool::new(false);
        let before = snapshot.compose(&stop).unwrap();
        let peek = |active| {
            doc.state
                .canvas
                .borrow_mut()
                .translation
                .as_mut()
                .unwrap()
                .key_peek = active;
        };
        peek(true);
        assert!(Source::capture(&doc.state).is_none());
        assert!(!original.current(&doc.state));
        peek(false);
        fixture::edit(&doc);
        assert!(!original.current(&doc.state));
        let (edited, latest) = Source::capture(&doc.state).unwrap();
        assert!(latest.current(&doc.state));
        assert_ne!(before.pixels, edited.compose(&stop).unwrap().pixels);
    });
}
