//! Offscreen pixels from production software Canvas: extension overlays stay outside base-image/export models, and zoom reuses the same view.
use super::*;
use crate::desktop::extension_visuals::{clear, Views};
use crate::desktop::presentation_readback_test::Pixels;
fn read(c: &mut Canvas) -> Pixels {
    drop(c.take_submission(false).unwrap());
    c.target.as_ref().unwrap().surface.readback_for_test()
}
fn image() -> Image {
    Image {
        width: 64,
        height: 64,
        pixels: vec![255; 64 * 64 * 4].into(),
    }
}
#[test]
fn production_canvas_and_zoom_snapshot_share_clipped_overlay_without_baking_source() {
    for trust in ["trusted", "unsigned_developer"] {
        software_tests::fixture_mode(true, |_, hwnd| {
            let mut c = Canvas::new(Some(image())).unwrap();
            c.pinned = true;
            c.viewport = Viewport {
                origin: Point::default(),
                scale: 1.,
            };
            c.software_renderer = true;
            let mut data = crate::extension_visual::tests::catalog_value();
            data["plugins"][0]["trustStatus"] = trust.into();
            let catalog = crate::loom_extension_snapshot::Snapshot::parse(
                &serde_json::to_vec(&data).unwrap(),
            )
            .unwrap();
            let store = crate::extension_visual::tests::attachments();
            c.extension_views = Some(
                Views::prepare(
                    crate::extension_visual::project(Some(&catalog), &store, 4),
                    [64.; 2],
                )
                .unwrap()
                .bind(&c, None),
            );
            c.paint(hwnd, 64, 64, 96).unwrap();
            let pixels = read(&mut c);
            let at = |x: usize, y: usize| &pixels.bytes[(y * 64 + x) * 4..(y * 64 + x + 1) * 4];
            assert_eq!(at(5, 7), &[0, 0, 255, 255]);
            assert_eq!(at(3, 7), &[255; 4]);
            assert!(c.image.as_ref().unwrap().pixels.iter().all(|v| *v == 255));
            assert!(c.editor.record_pin_change(
                crate::editor::PinValue::Opacity {
                    mini: false,
                    value: 1.
                },
                crate::editor::PinValue::Opacity {
                    mini: false,
                    value: 0.5
                },
            ));
            let mut copy = c.zoom_snapshot(None).unwrap().unwrap();
            copy.paint(hwnd, 64, 64, 96).unwrap();
            assert_eq!(&*read(&mut copy).bytes, &*pixels.bytes);
            clear(&mut c);
            copy.paint(hwnd, 64, 64, 96).unwrap();
            assert!(read(&mut copy).bytes.iter().all(|v| *v == 255));
        });
    }
}
#[test]
fn empty_auto_height_scene_does_not_fill_its_overlay_bounds() {
    software_tests::fixture_mode(true, |_, hwnd| {
        let mut c = Canvas::new(Some(image())).unwrap();
        c.pinned = true;
        c.software_renderer = true;
        c.viewport = Viewport {
            origin: Point::default(),
            scale: 1.,
        };
        let mut visual = crate::extension_visual::project(
            Some(&crate::extension_visual::tests::catalog()),
            &crate::extension_visual::tests::attachments(),
            4,
        );
        visual[0].scene.as_object_mut().unwrap().remove("layout");
        c.extension_views = Some(Views::prepare(visual, [64.; 2]).unwrap().bind(&c, None));
        c.paint(hwnd, 64, 64, 96).unwrap();
        assert!(read(&mut c).bytes.iter().all(|v| *v == 255));
    });
}
#[test]
fn external_frame_guard_rejects_changed_source_and_rebinds_zoom_without_baking_overlay() {
    software_tests::fixture_mode(true, |state, hwnd| {
        let mut c = Canvas::new(Some(image())).unwrap();
        c.pinned = true;
        c.viewport = Viewport {
            origin: Point::default(),
            scale: 1.,
        };
        c.software_renderer = true;
        let frame =
            crate::desktop::display_frame::Frame::capture(state.unit_id.clone(), image(), None);
        let replacement =
            crate::desktop::display_frame::Frame::capture(state.unit_id.clone(), image(), None);
        c.extension_views = Some(
            Views::prepare(
                crate::extension_visual::project(
                    Some(&crate::extension_visual::tests::catalog()),
                    &crate::extension_visual::tests::attachments(),
                    4,
                ),
                [64.; 2],
            )
            .unwrap()
            .bind(&c, Some(&frame)),
        );
        c.paint_display(hwnd, 64, 64, 96, Some(&frame)).unwrap();
        let original = read(&mut c);
        assert_eq!(
            &original.bytes[(7 * 64 + 5) * 4..(7 * 64 + 6) * 4],
            &[0, 0, 255, 255]
        );
        assert!(frame.image.pixels.iter().all(|v| *v == 255));
        let mut copy = c.zoom_snapshot(Some(&frame)).unwrap().unwrap();
        copy.paint_display(hwnd, 64, 64, 96, Some(&frame)).unwrap();
        assert_eq!(&*read(&mut copy).bytes, &*original.bytes);
        // Synchronous paint after source replacement may precede Application catalog settlement; never draw the previous source's scene.
        for canvas in [&mut c, &mut copy] {
            canvas
                .paint_display(hwnd, 64, 64, 96, Some(&replacement))
                .unwrap();
            assert!(read(canvas).bytes.iter().all(|v| *v == 255));
        }
        assert!(c
            .zoom_snapshot(Some(&replacement))
            .unwrap()
            .unwrap()
            .extension_views
            .is_none());
        clear(&mut c);
        copy.paint_display(hwnd, 64, 64, 96, Some(&frame)).unwrap();
        assert!(read(&mut copy).bytes.iter().all(|v| *v == 255));
    });
}
#[test]
fn selection_highlight_updates_the_same_canvas_and_shared_complete_zoom_snapshot() {
    software_tests::fixture_mode(true, |_, hwnd| {
        let mut c = Canvas::new(Some(image())).unwrap();
        c.pinned = true;
        c.software_renderer = true;
        c.viewport = Viewport {
            origin: Point::default(),
            scale: 1.,
        };
        let mut visuals = crate::extension_visual::project(
            Some(&crate::extension_visual::tests::catalog()),
            &crate::extension_visual::tests::attachments(),
            4,
        );
        visuals[0].scene = serde_json::json!({"id":"text","type":"text","props":{"text":"Native","selectable":true},
            "layout":{"width":32,"height":20}});
        c.extension_views = Some(Views::prepare(visuals, [64.; 2]).unwrap().bind(&c, None));
        let views = c.extension_views.as_ref().unwrap().shared();
        c.paint(hwnd, 64, 64, 96).unwrap();
        let before = read(&mut c);
        let r = views.rects()[0];
        let point = [r.left + 0.1, r.top + 2.];
        views.begin(point, false).unwrap();
        views.finish([100., point[1]], Default::default()).unwrap();
        c.paint(hwnd, 64, 64, 96).unwrap();
        let selected = read(&mut c);
        assert_ne!(&*selected.bytes, &*before.bytes);
        let mut copy = c.zoom_snapshot(None).unwrap().unwrap();
        copy.paint(hwnd, 64, 64, 96).unwrap();
        assert_eq!(&*read(&mut copy).bytes, &*selected.bytes);
        views.cancel(true);
        copy.paint(hwnd, 64, 64, 96).unwrap();
        assert_eq!(&*read(&mut copy).bytes, &*before.bytes);
    });
}
#[test]
fn offline_badge_uses_production_canvas_and_shared_zoom_without_activating_ocr() {
    software_tests::fixture_mode(true, |_, hwnd| {
        let mut c = Canvas::new(Some(image())).unwrap();
        c.pinned = true;
        c.software_renderer = true;
        c.viewport = Viewport {
            origin: Point::default(),
            scale: 1.,
        };
        let store = crate::extension_visual::availability_tests::text_store();
        c.paint(hwnd, 96, 64, 96).unwrap();
        let baseline = read(&mut c);
        c.extension_views = Some(
            Views::prepare(crate::extension_visual::project(None, &store, 4), [64.; 2])
                .unwrap()
                .bind(&c, None),
        );
        assert!(!c.extension_views.as_ref().unwrap().active(&c, None, false));
        c.paint(hwnd, 64, 64, 96).unwrap();
        let first = read(&mut c);
        assert_ne!(
            &first.bytes[(27 * 64 + 10) * 4..(27 * 64 + 11) * 4],
            &[255; 4]
        );
        assert_eq!(
            &first.bytes[(27 * 64 + 61) * 4..(27 * 64 + 62) * 4],
            &[255; 4]
        );
        let mut copy = c.zoom_snapshot(None).unwrap().unwrap();
        copy.paint(hwnd, 96, 64, 96).unwrap();
        let resized = read(&mut copy);
        assert_ne!(
            &resized.bytes[(27 * 96 + 70) * 4..(27 * 96 + 71) * 4],
            &baseline.bytes[(27 * 96 + 70) * 4..(27 * 96 + 71) * 4]
        );
        c.paint(hwnd, 96, 64, 96).unwrap();
        assert_eq!(&*read(&mut c).bytes, &*resized.bytes);
        clear(&mut c);
        copy.paint(hwnd, 96, 64, 96).unwrap();
        assert_eq!(&*read(&mut copy).bytes, &*baseline.bytes);
    });
}
#[test]
fn full_unit_percentage_overlay_maps_to_pin_viewport_and_reflows_on_resize() {
    software_tests::fixture_mode(true, |_, hwnd| {
        let mut c = Canvas::new(Some(image())).unwrap();
        c.pinned = true;
        c.software_renderer = true;
        c.viewport = Viewport {
            origin: Point::default(),
            scale: 1.,
        };
        let mut data = crate::extension_visual::tests::catalog_value();
        data["contributions"]["renderers"][0]["payload"]["payload"]["bounds"] =
            serde_json::json!({"x":0,"y":0,"width":8192,"height":8192});
        let catalog =
            crate::loom_extension_snapshot::Snapshot::parse(&serde_json::to_vec(&data).unwrap())
                .unwrap();
        let mut store = crate::extension_visual::tests::attachments();
        let mut raw = serde_json::to_value(&store.items()[0]).unwrap();
        raw["payload"]["surfaceScene"] = serde_json::json!({
            "id":"ocr-overlay-root",
            "type":"stack",
            "layout":{"position":"relative","width":"100%","height":"100%"},
            "children":[{
                "id":"ocr-block-0",
                "type":"stack",
                "layout":{"position":"absolute","left":"25%","top":"25%","width":"50%","height":"50%"},
                "style":{"background":"#ff0000","borderColor":null,"borderWidth":null},
                "children":[{
                    "id":"ocr-text-0",
                    "type":"text",
                    "props":{"text":"OCR","selectable":true},
                    "layout":{"width":"100%","height":"100%"},
                    "style":{"color":"#111111","whiteSpace":"nowrap"}
                }]
            }]
        });
        raw["payloadDigest"] = crate::unit_attachment_json::digest(&raw["payload"]).into();
        store = crate::unit_attachment_store::tests::store(vec![raw]);
        c.extension_views = Some(
            Views::prepare(
                crate::extension_visual::project(Some(&catalog), &store, 4),
                [64.; 2],
            )
            .unwrap()
            .bind(&c, None),
        );
        let views = c.extension_views.as_ref().unwrap().shared();
        assert_eq!(views.rects().len(), 1);
        assert!((views.rects()[0].left - 16.).abs() < 1.5);
        assert!((views.rects()[0].right - 48.).abs() < 1.5);
        c.paint(hwnd, 64, 64, 96).unwrap();
        let first = read(&mut c);
        // Neither a legacy block fill nor replacement glyphs may cover the source.
        assert!(
            first.bytes.iter().all(|&v| v == 255),
            "OCR changed source pixels"
        );
        assert_eq!(&first.bytes[(4 * 64 + 4) * 4..(4 * 64 + 5) * 4], &[255; 4]);
        c.paint(hwnd, 96, 64, 96).unwrap();
        let _ = read(&mut c);
        assert!((views.rects()[0].left - 24.).abs() < 1.5);
        assert!((views.rects()[0].right - 72.).abs() < 1.5);

        // The plugin also wraps selectable rows in a clickable stack. A false
        // positive on a file icon must leave even the original edges intact.
        clear(&mut c);
        let mut pixels = [24, 24, 24, 255].repeat(64 * 64);
        for y in 18..46 {
            for x in 21..43 {
                if x == 21 || x == 42 || y == 18 || y == 45 {
                    let offset = (y * 64 + x) * 4;
                    pixels[offset..offset + 3].copy_from_slice(&[175, 174, 173]);
                }
            }
        }
        let mut pin = Canvas::new(Some(Image {
            pixels: pixels.into(),
            ..image()
        }))
        .unwrap();
        pin.pinned = true;
        pin.software_renderer = true;
        pin.viewport = c.viewport;
        pin.paint(hwnd, 64, 64, 96).unwrap();
        let original = read(&mut pin);
        let mut raw = serde_json::to_value(&store.items()[0]).unwrap();
        let row = &mut raw["payload"]["surfaceScene"]["children"][0];
        row["events"] = serde_json::json!({"click":"neuro.official/ocr.copy-block"});
        row["props"] = serde_json::json!({"eventPayload":{"blockIndex":0,"text":"G"}});
        row["children"][0]["props"]["text"] = "G".into();
        raw["payloadDigest"] = crate::unit_attachment_json::digest(&raw["payload"]).into();
        let store = crate::unit_attachment_store::tests::store(vec![raw]);
        let data = crate::extension_visual::tests::clickable_ocr_catalog();
        let catalog =
            crate::loom_extension_snapshot::Snapshot::parse(&serde_json::to_vec(&data).unwrap())
                .unwrap();
        let visuals = crate::extension_visual::project(Some(&catalog), &store, 4);
        assert_eq!(
            visuals[0].scene["children"][0]["events"]["click"],
            "neuro.official/ocr.copy-block"
        );
        let bound = Views::prepare(visuals, [64.; 2]).unwrap().bind(&pin, None);
        let views = bound.shared();
        pin.extension_views = Some(bound);
        pin.paint(hwnd, 64, 64, 96).unwrap();
        assert_eq!(&*read(&mut pin).bytes, &*original.bytes);
        let point = [28., 30.];
        assert_eq!(views.ocr_row(&views.hit(point).unwrap()), Some(0));
        assert!(views.begin(point, false).unwrap());
        assert!(matches!(views.finish(point, Default::default()).unwrap(),
            crate::desktop::extension_visuals::Outcome::Copy(text) if text == "G"));
    });
}
#[test]
fn standalone_offline_ocr_scene_renders_in_place_and_copies_block_on_click() {
    software_tests::fixture_mode(true, |_, hwnd| {
        let mut c = Canvas::new(Some(image())).unwrap();
        c.pinned = true;
        c.software_renderer = true;
        c.viewport = Viewport {
            origin: Point::default(),
            scale: 1.,
        };
        let bgra = vec![0xFFu8; 64 * 64 * 4];
        let doc = otter_core::native_ocr_text::OcrDocument {
            source_width: 64,
            source_height: 64,
            full_text: "Invoice 2026".into(),
            lines: vec![otter_core::native_ocr_text::LineBox {
                text: "Invoice 2026".into(),
                left: 8.0,
                top: 16.0,
                width: 48.0,
                height: 16.0,
                words: Vec::new(),
            }],
        };
        let scene = otter_core::native_ocr_scene::build_surface_scene(&doc, &bgra);
        let visual = crate::extension_visual::local_ocr(&scene, 7).expect("valid local ocr visual");
        let bound = Views::prepare(vec![visual], [64., 64.])
            .unwrap()
            .bind(&c, None);
        assert!(bound.active(&c, None, false));
        assert!(!bound.active(&c, None, true));
        let views = bound.shared();
        assert_eq!(views.rects().len(), 1);
        assert!((views.rects()[0].left - 8.).abs() < 1.5);
        assert!((views.rects()[0].top - 16.).abs() < 1.5);
        assert!(views.begin([20., 24.], false).unwrap());
        let outcome = views
            .finish([20., 24.], crate::surface_click_event::Modifiers::default())
            .unwrap();
        assert!(matches!(
            outcome,
            crate::desktop::extension_visuals::Outcome::Copy(text) if text == "Invoice 2026"
        ));
        c.extension_views = Some(bound);
        c.paint(hwnd, 64, 64, 96).unwrap();
        assert!(read(&mut c).bytes.iter().all(|&v| v == 255));
    });
}
