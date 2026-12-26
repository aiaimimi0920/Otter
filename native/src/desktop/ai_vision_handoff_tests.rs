//! Integration tests for W3-6 AI Coding visual token optimization (trim + Optimal1568 + 0..=1000 JSON).
use super::*;
use crate::{
    desktop::{self, workspace_window_fixture as windows_fixture},
    text_annotation::{TextAnnotation, TextBox},
    viewport::Point,
};
use otter_core::wave3_prefs::{AiMaxLongEdge, AiVisionPrefs};
use std::fs;

fn large_bordered_image() -> desktop::image::Image {
    let (w, h) = (2400u32, 1600u32);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    for p in pixels.chunks_exact_mut(4) {
        p.copy_from_slice(&[20, 24, 32, 255]);
    }
    // Inner content occupies [200..2200, 200..1400] -> trimmed w/ 8px margin: [192..2208, 192..1408] (2016x1216)
    for y in 200..1400 {
        for x in 200..2200 {
            let i = ((y * w + x) * 4) as usize;
            pixels[i..i + 4].copy_from_slice(&[238, 242, 246, 255]);
        }
    }
    desktop::image::Image {
        width: w,
        height: h,
        pixels: pixels.into(),
    }
}

#[test]
fn ai_vision_handoff_trims_resizes_optimal1568_remaps_callout_and_respects_private_mode() {
    windows_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let root = tests::Root::new();
        let doc = desktop::document_window::DocumentWindow::create(
            windows_fixture::register(),
            State::new(Some(large_bordered_image()), true).unwrap(),
            false,
        )
        .unwrap();
        let (h, s) = (doc.window.0, &*doc.state);
        assert_eq!(s.ai_vision_prefs.get(), AiVisionPrefs::default());
        {
            let mut c = s.canvas.borrow_mut();
            c.pinned = true;
            // Badge targeting center (1200, 800)
            c.editor
                .insert_serial(Point { x: 1200., y: 800. }, 16., "Arial")
                .unwrap()
                .unwrap();
            // Off-center callout distinguishes source, cropped, and output coordinates.
            let callout = TextAnnotation::new("Align button", "Arial", 18., false)
                .unwrap()
                .with_geometry(TextBox::new(140., 1.))
                .with_callout(Point { x: 696., y: 496. })
                .unwrap();
            c.editor
                .insert_text(
                    Point { x: 1000., y: 560. },
                    Point { x: 140., y: 40. },
                    callout,
                )
                .unwrap()
                .unwrap();
            // Plain text annotation
            let note = TextAnnotation::new("Header note", "Arial", 18., false)
                .unwrap()
                .with_geometry(TextBox::new(140., 1.));
            c.editor
                .insert_text(Point { x: 600., y: 400. }, Point { x: 140., y: 40. }, note)
                .unwrap()
                .unwrap();
        }

        // Default: Optimal1568 + trim_solid_margins = true
        let offers = desktop::clipboard::capture_extension_copy(|| {
            launch(h, s, root.0.clone(), 101, true).unwrap();
            tests::wait(s);
            finish(h, s, || 101).unwrap();
        });
        assert_eq!(offers.len(), 1);
        let json_str = String::from_utf16(offers[0].strip_suffix(&[0]).unwrap()).unwrap();
        let data: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        let out_w = data["width"].as_u64().unwrap() as u32;
        let out_h = data["height"].as_u64().unwrap() as u32;
        assert_eq!(out_w, 1568);
        assert_eq!(out_h, 946);
        assert_eq!(
            data["details"]["physicalSize"],
            serde_json::json!([2400, 1600])
        );
        assert_eq!(
            data["details"]["outputSize"],
            serde_json::json!([out_w, out_h])
        );
        assert_eq!(data["details"]["solidMarginTrimmed"], true);
        assert!(data["details"]["dpiScalePct"].as_u64().unwrap() >= 100);
        assert!(data["details"]["logicalDipSize"].as_array().unwrap().len() == 2);

        let anns = data["details"]["annotations"].as_array().unwrap();
        assert_eq!(anns.len(), 3);
        let callout = anns
            .iter()
            .find(|a| a["kind"] == "callout")
            .expect("callout");
        let n_pt = callout["normalizedTarget1000"].as_array().unwrap();
        let nx = n_pt[0].as_i64().unwrap();
        let ny = n_pt[1].as_i64().unwrap();
        assert!(nx == 250 && ny == 250, "callout norm={n_pt:?}");

        assert_eq!(callout["target"], serde_json::json!([392.0, 236.5]));
        let check_png = |path: &str| {
            let image = desktop::export::decode_png(fs::read(path).unwrap());
            assert_eq!((image.width, image.height), (1568, 946));
        };
        check_png(data["pngPath"].as_str().unwrap());
        let paths = desktop::clipboard::capture_extension_copy(|| {
            launch(h, s, root.0.clone(), 104, false).unwrap();
            tests::wait(s);
            finish(h, s, || 104).unwrap();
        });
        assert_eq!(paths.len(), 1);
        check_png(&String::from_utf16(paths[0].strip_suffix(&[0]).unwrap()).unwrap());
        // Original + no trim preserves exact 2400x1600
        let temporary = AiVisionPrefs {
            max_long_edge: AiMaxLongEdge::Original,
            trim_solid_margins: false,
        };
        s.ai_vision_prefs.set(temporary);
        let orig_offers = desktop::clipboard::capture_extension_copy(|| {
            launch(h, s, root.0.clone(), 102, true).unwrap();
            tests::wait(s);
            finish(h, s, || 102).unwrap();
        });
        let orig_data: serde_json::Value = serde_json::from_str(
            &String::from_utf16(orig_offers[0].strip_suffix(&[0]).unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(orig_data["width"], 2400);
        assert_eq!(orig_data["height"], 1600);
        assert_eq!(orig_data["details"]["solidMarginTrimmed"], false);
        assert_eq!(s.ai_vision_prefs.get(), temporary);
        let original =
            desktop::export::decode_png(fs::read(orig_data["pngPath"].as_str().unwrap()).unwrap());
        assert_eq!((original.width, original.height), (2400, 1600));
        assert_eq!(&original.pixels[..4], &[20, 24, 32, 255]);
        assert_eq!(
            &original.pixels[(2400 * 200 + 200) * 4..][..4],
            &[238, 242, 246, 255]
        );

        // Private / force_redaction omits details and ocrText completely
        let mut pol = s.pin_interaction.get();
        pol.force_redaction = true;
        s.pin_interaction.set(pol);
        s.ai_vision_prefs.set(AiVisionPrefs::default());
        let priv_offers = desktop::clipboard::capture_extension_copy(|| {
            launch(h, s, root.0.clone(), 103, true).unwrap();
            tests::wait(s);
            finish(h, s, || 103).unwrap();
        });
        let priv_data: serde_json::Value = serde_json::from_str(
            &String::from_utf16(priv_offers[0].strip_suffix(&[0]).unwrap()).unwrap(),
        )
        .unwrap();
        assert!(priv_data.get("details").is_none());
        assert!(priv_data.get("ocrText").is_none());
        assert_eq!(priv_data["width"], 1568);
    });
}
