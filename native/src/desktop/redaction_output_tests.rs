//! Synthetic pin enters via the edit strip's property and pointer handlers.
//! Check the independent external encodings, not a mock renderer's call count.
use super::*;
use crate::{
    desktop::{self, clipboard_editable, export, image::Image},
    editor::Tool,
    stroke_style::Color,
    viewport::Point,
};
use std::sync::Arc;

fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}
pub(in crate::desktop) fn fixture(rect: bool) -> Canvas {
    fixture_sized(rect, 64, 64)
}
pub(in crate::desktop) fn fixture_sized(rect: bool, width: u32, height: u32) -> Canvas {
    let mut c = Canvas::new(Some(Image {
        width,
        height,
        pixels: [31, 77, 95, 255].repeat((width * height) as usize).into(),
    }))
    .unwrap();
    c.pinned = true;
    c.viewport.origin = Point::default();
    c.select_tool(desktop::tool_commands::tool_for_command(0x4d).unwrap());
    assert_eq!(
        fields::fields(&c).iter().map(|f| f.id).collect::<Vec<_>>(),
        vec![EFFECT_RECT, WIDTH, CELL, MOSAIC_MODE]
    );
    assert!(c.select_solid_redact());
    assert_eq!(
        fields::fields(&c).iter().map(|f| f.id).collect::<Vec<_>>(),
        vec![EFFECT_RECT, WIDTH, SOLID_COLOR]
    );
    unsafe {
        color_picker::apply_mask(
            &mut c,
            neuro_mini_ui::ColorAction::Apply(neuro_mini_ui::Rgba {
                r: 64,
                g: 64,
                b: 64,
                a: 0,
            }),
        );
        color_picker::apply_mask(&mut c, neuro_mini_ui::ColorAction::Cancel);
        if rect {
            apply::value(&mut c, EFFECT_RECT, None).unwrap();
        }
    }
    let a = point(10.2, 10.3);
    let b = point(30.7, 30.8);
    assert!(c.pointer_down(a));
    assert!(c.pointer_move(b));
    assert!(c.pointer_up(b));
    assert_eq!(c.editor.elements().len(), 1);
    assert!(c.editor.undo());
    assert!(c.editor.elements().is_empty());
    assert!(!c.editor.undo());
    assert!(c.editor.redo());
    c
}
fn pixel(bytes: &[u8], x: usize, y: usize) -> &[u8] {
    &bytes[(64 * y + x) * 4..(64 * y + x + 1) * 4]
}
#[test]
#[cfg(any(
    not(feature = "scoped-tests"),
    feature = "test-canvas",
    feature = "test-capture"
))]
fn solid_property_gesture_survives_session_and_sequence_bound_editable_paste() {
    let _apt = desktop::Apartment::new().unwrap();
    for rect in [false, true] {
        let c = fixture(rect);
        let bytes =
            crate::session_vector_write::encode(&c.editor, None, |_| unreachable!()).unwrap();
        let raw =
            serde_json::value::RawValue::from_string(String::from_utf8(bytes).unwrap()).unwrap();
        let editor = crate::session_vectors::restore(Some(&raw)).unwrap().editor;
        let first = &editor.elements()[0];
        assert_eq!(first.solid_mask, Some(Color(64, 64, 64)));
        assert_eq!(first.effect_rect, rect);
        let original = first.points.clone();
        let mut cache = clipboard_editable::Cache::default();
        cache.published(
            45,
            Some(Arc::new(clipboard_editable::Content {
                editor,
                image: c.image.unwrap(),
                opacity: 1.,
                frame_style: Default::default(),
                capture_source: None,
                origin: None,
            })),
        );
        let content = cache.matching(45).unwrap();
        let mut pasted = content.prepare(|| false).unwrap().editable.unwrap().editor;
        assert!(pasted.translate(0, point(3., 4.)).unwrap());
        assert_ne!(pasted.elements()[0].points, original);
        assert!(pasted.undo());
        assert_eq!(pasted.elements()[0].points, original);
        assert_eq!(content.editor.elements()[0].points, original);
        assert!(cache.matching(46).is_none());
    }
}
#[test]
#[cfg(any(
    not(feature = "scoped-tests"),
    feature = "test-canvas",
    feature = "test-capture"
))]
fn solid_published_bitmaps_and_lens_only_sample_flattened_pixels() {
    let _apt = desktop::Apartment::new().unwrap();
    let mut c = fixture(true);
    let image = c.image.as_ref().unwrap();
    let style = export::style::Snapshot::default();
    let payload = style.clipboard(image, &c.editor, 1.).unwrap();
    let png = export::decode_png(payload.png.to_vec());
    for data in [&png.pixels[..], &payload.dibv5[124..]] {
        for (x, y) in [(10, 10), (10, 30), (30, 10), (30, 30), (16, 16)] {
            assert_eq!(pixel(data, x, y), [64, 64, 64, 255], "{x},{y}");
        }
        assert_eq!(pixel(data, 9, 9), [31, 77, 95, 255]);
    }
    c.editor.begin(Tool::Magnifier, point(37., 37.)).unwrap();
    c.editor.extend(point(57., 57.)).unwrap();
    assert!(c.editor.commit());
    c.editor.move_lens_handle(1, 0, point(18.5, 18.5)).unwrap();
    let composed = export::decode_png(style.encoded_png(image, &c.editor, 1.).unwrap().to_vec());
    assert_eq!(pixel(&composed.pixels, 47, 47), [64, 64, 64, 255]);
}

#[test]
#[cfg(any(
    not(feature = "scoped-tests"),
    feature = "test-canvas",
    feature = "test-capture"
))]
fn solid_hidden_source_changes_do_not_change_export_drag_or_one_way_bytes() {
    use export::codec::{Format, Source};
    use std::sync::atomic::AtomicBool;
    let _apt = desktop::Apartment::new().unwrap();
    let c = fixture(true);
    let stop = AtomicBool::new(false);
    let make = |hidden: [u8; 4]| {
        let mut bytes = [31, 77, 95, 255].repeat(4096);
        for y in 10..=30 {
            for x in 10..=30 {
                bytes[(y * 64 + x) * 4..(y * 64 + x + 1) * 4].copy_from_slice(&hidden);
            }
        }
        Source {
            image: Image {
                width: 64,
                height: 64,
                pixels: bytes.into(),
            },
            editor: c.editor.export_overlay_snapshot(),
            style: Default::default(),
            opacity: 1.,
        }
    };
    let (a, b) = (make([0, 0, 0, 255]), make([99, 198, 228, 255]));
    for fmt in [
        Format::Png,
        Format::Jpeg(90),
        Format::WebpLossless,
        Format::WebpLossy(80),
    ] {
        assert_eq!(
            a.encode(fmt, &stop).unwrap(),
            b.encode(fmt, &stop).unwrap(),
            "{fmt:?}"
        );
    }
    let drag = |s: &Source| s.style.png(&s.image, &s.editor, 1.).unwrap().0;
    assert_eq!(drag(&a), drag(&b));
    let canonical = br#"{"stickers":[{"id":"target","w":64,"h":64}]}"#.to_vec().into();
    let projection = |s: &Source| {
        export::projection::target_frame(
            &canonical,
            "target",
            &s.image,
            &s.editor,
            export::projection::Presentation {
                opacity: 1.,
                kind: crate::projection_delivery::sender::Kind::Sticker,
                geometry: None,
            },
            &stop,
        )
        .unwrap()
        .png
    };
    let projected = projection(&a);
    assert_eq!(projected, projection(&b));
    assert_eq!(
        pixel(&export::decode_png(projected.to_vec()).pixels, 16, 16),
        [64, 64, 64, 255]
    );
}

#[test]
#[cfg(any(
    not(feature = "scoped-tests"),
    feature = "test-canvas",
    feature = "test-capture"
))]
fn subpixel_redaction_survives_crop_and_strip_in_encoded_png_and_history() {
    use crate::{crop_geometry::Rect, editor::Editor, erase_layers::Layers, raster_strip::Axis};
    use otter_runtime::editor_strip::StripOp;
    let _apt = desktop::Apartment::new().unwrap();
    for crop in [false, true] {
        let image = Image {
            width: 64,
            height: 64,
            pixels: [31, 77, 95, 255].repeat(64 * 64).into(),
        };
        let mut editor = Editor::with_layers(Layers {
            size: (64, 64),
            base: image.pixels.clone(),
            annotations: None,
            annotation_size: None,
        })
        .unwrap();
        editor.set_style(editor.style().with_solid_mask(Some(Color(64, 64, 64))));
        editor.begin(Tool::Mosaic, point(9.5, 10.25)).unwrap();
        editor.mark_effect_rect().unwrap();
        editor.extend(point(20.0, 14.75)).unwrap();
        assert!(editor.commit());
        let op = if crop {
            assert!(editor
                .crop_to(Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 10.0,
                    height: 64.0
                })
                .unwrap());
            StripOp::Cut {
                axis: Axis::Horizontal,
                start: 32,
                end: 40,
                seam_hint: false,
            }
        } else {
            StripOp::Cut {
                axis: Axis::Vertical,
                start: 10,
                end: 20,
                seam_hint: false,
            }
        };
        let style = export::style::Snapshot::default();
        let encode = |editor: &Editor| {
            export::decode_png(style.encoded_png(&image, editor, 1.0).unwrap().to_vec())
        };
        let before = encode(&editor);
        let plan = editor
            .prepare_strip(op)
            .unwrap()
            .unwrap()
            .compute(|| false)
            .unwrap();
        assert!(editor.commit_strip(plan).unwrap());
        let after = encode(&editor);
        assert_eq!(
            (after.width, after.height),
            if crop { (10, 56) } else { (54, 64) }
        );
        for y in 10..15usize {
            let at = (y * after.width as usize + 9) * 4;
            assert_eq!(
                &after.pixels[at..at + 4],
                [64, 64, 64, 255],
                "crop={crop}, y={y}"
            );
            assert_eq!(&after.pixels[at - 4..at], [31, 77, 95, 255]);
        }
        assert!(editor.undo());
        assert_eq!(&encode(&editor).pixels[..], &before.pixels[..]);
        assert!(editor.redo());
        assert_eq!(&encode(&editor).pixels[..], &after.pixels[..]);
    }
}
