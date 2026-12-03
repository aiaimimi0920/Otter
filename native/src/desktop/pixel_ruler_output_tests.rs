//! Decode actual PNG and Art input objects; no files outside the opt-in evidence directory.
use super::*;
use crate::desktop::{self as d, export};
use otter_core::pixel_rulers::{Kind, Mark, Visibility};
#[test]
fn rulers_are_opt_in_in_png_and_real_art_input_and_never_in_plain_snapshot() {
    let _apt = d::Apartment::new().unwrap();
    let mut c = d::edit_properties::redaction_output_tests::fixture_sized(true, 320, 240);
    c.ruler.list.bind(&c.editor);
    c.ruler.list.marks.push(Mark {
        kind: Kind::Line,
        points: [[40., 50.], [180., 50.], [0., 0.]],
        em: 12.,
        bounds: [0., 0., 320., 240.],
    });
    c.ruler.list.changed();
    let unit = UnitId::parse("ruler-input").unwrap();
    let baseline = export::decode_png(
        export::style::Snapshot::default()
            .encoded_png(c.image.as_ref().unwrap(), &c.editor, 1.)
            .unwrap()
            .to_vec(),
    );
    let original_elements = c.editor.elements().len();
    for mode in [
        Visibility::Measuring,
        Visibility::Always,
        Visibility::Export,
    ] {
        c.ruler.list.visibility = mode;
        c.ruler.list.changed();
        let (image, editor) = d::display_snapshot::output(&c, None).unwrap();
        let png = export::style::Snapshot::default()
            .encoded_png(&image, &editor, 1.)
            .unwrap();
        let decoded = export::decode_png(png.to_vec());
        let source = Source::capture_canvas("image".into(), unit.clone(), &c).unwrap();
        let batch = prepare(
            unit.clone(),
            c.editor.document_stamp(),
            vec![source],
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(batch.resources.len(), 1);
        let input = export::decode_png(batch.resources[0].image.png().to_vec());
        assert_eq!(
            &*input.pixels, &*decoded.pixels,
            "Art and PNG must share the exact ruler recipe"
        );
        assert_eq!(decoded.width, 320);
        assert_eq!(decoded.height, 240);
        let at = |x: usize, y: usize| &decoded.pixels[(y * 320 + x) * 4..(y * 320 + x + 1) * 4];
        assert_eq!(
            at(20, 20),
            [64, 64, 64, 255],
            "opaque redaction stays overwritten"
        );
        if mode == Visibility::Export {
            assert_ne!(&*decoded.pixels, &*baseline.pixels);
            assert_ne!(
                at(90, 50),
                [31, 77, 95, 255],
                "line is physically in exported pixels"
            );
            if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
                use std::io::Write;
                let dir = std::path::Path::new(&dir);
                std::fs::File::create_new(dir.join("rulers-export.png"))
                    .unwrap()
                    .write_all(&png)
                    .unwrap();
                std::fs::File::create_new(dir.join("rulers-art-input.png"))
                    .unwrap()
                    .write_all(&batch.resources[0].image.png())
                    .unwrap();
            }
        } else {
            assert_eq!(&*decoded.pixels, &*baseline.pixels);
        }
        let (_, plain) = d::display_snapshot::capture(&c, None).unwrap();
        assert_eq!(
            plain.elements().len(),
            original_elements,
            "clipboard/AI snapshots remain ruler-free"
        );
        let stamp = d::display_snapshot::Stamp::capture(&c, None);
        c.ruler.list.changed();
        assert!(
            !stamp.matches(&c, None),
            "late export cannot publish obsolete rulers"
        );
    }
    assert_eq!(c.editor.elements().len(), original_elements);
}
#[test]
fn ruler_art_stamp_rejects_replaced_document_and_changed_export_permission() {
    let _apt = d::Apartment::new().unwrap();
    let state = d::State::new(
        Some(crate::image_decode::Image {
            width: 8,
            height: 8,
            pixels: [17, 33, 49, 255].repeat(64).into(),
        }),
        true,
    )
    .unwrap();
    let source = Source::capture_canvas(
        "image".into(),
        state.unit_id.clone(),
        &state.canvas.borrow(),
    )
    .unwrap();
    assert!(source.stamp.matches_state(&state));
    state.canvas.borrow_mut().ruler.list.changed();
    assert!(!source.stamp.matches_state(&state));
    let source = Source::capture_canvas(
        "image".into(),
        state.unit_id.clone(),
        &state.canvas.borrow(),
    )
    .unwrap();
    let mut c = state.canvas.borrow_mut();
    c.editor = c.editor.export_snapshot();
    drop(c);
    assert!(!source.stamp.matches_state(&state));
}
