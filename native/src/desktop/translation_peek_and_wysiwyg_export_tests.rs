//! Verify target-density rendering using real WIC/DirectWrite pixels; the paint-only HUD has no output authority.
use super::{translation_inline_edit_preserves_ocr_digest_and_persists_tests as fixture, *};
use crate::viewport::Point;
use otter_core::{export_zoom_policy::PinZoomSnapshot, pin_pixel_view::PixelViewConfig};
use std::sync::Arc;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB;

fn pixel(image: &image::Image, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * image.width + x) * 4) as usize;
    image.pixels[at..at + 4].try_into().unwrap()
}

fn snapshot(state: &State, scale: u32, clipboard: bool) -> image::Image {
    let canvas = state.canvas.borrow();
    let (base, editor) = if clipboard {
        display_snapshot::capture(&canvas, None)
    } else {
        display_snapshot::output(&canvas, None)
    }
    .unwrap();
    let mut style = export::style::Snapshot::capture_output(&canvas, None);
    if scale > 1 {
        let (w, h) = fixture::SIZE;
        style.zoom = Some(export::zoom::Request {
            snapshot: PinZoomSnapshot {
                natural_size: (w, h),
                display_size: (w * scale, h * scale),
                pixel_view: PixelViewConfig {
                    crisp_upscale: true,
                    show_grid: false,
                },
            },
            bake_grid: false,
        });
    }
    let png = if clipboard {
        style.clipboard(&base, &editor, 1.).unwrap().png
    } else {
        style.encoded_png(&base, &editor, 1.).unwrap()
    };
    export::decode_png(png.to_vec())
}

fn is_red([b, g, r, a]: [u8; 4]) -> bool {
    a == 255 && r > 210 && g < 45 && b < 45
}

fn is_ink([b, g, r, _]: [u8; 4]) -> bool {
    r > 120 && g > 120 && b > 120
}

#[test]
fn translation_peek_and_wysiwyg_export_keeps_vectors_excludes_chrome_at_both_densities() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let doc = fixture::pin(true, false);
        let state = &doc.state;
        let hwnd = doc.window.0;
        let old = display_snapshot::Stamp::capture(&state.canvas.borrow(), None);
        let machine = snapshot(state, 1, false);
        fixture::edit(&doc);
        assert!(!old.matches(&state.canvas.borrow(), None));
        let edited_stamp = display_snapshot::Stamp::capture(&state.canvas.borrow(), None);
        let edited = snapshot(state, 1, false);
        assert_ne!(
            machine.pixels, edited.pixels,
            "DirectWrite must use the user edit"
        );
        assert_eq!(snapshot(state, 1, true).pixels, edited.pixels);
        let original = fixture::base();
        let p = (37, 70);
        assert!(is_ink(pixel(&original, p.0, p.1)));
        assert!(
            !is_ink(pixel(&edited, p.0, p.1)),
            "old glyph should be erased"
        );
        assert!(
            is_red(pixel(&edited, 110, 58)),
            "arrow must overlay the replacement"
        );
        assert!((62..86).any(|y| (65..165).any(|x| is_ink(pixel(&edited, x, y)))));
        {
            let mut canvas = state.canvas.borrow_mut();
            let layer = canvas.translation.as_mut().unwrap();
            layer.hover = Some(Point { x: 54., y: 62. });
            layer.opened = std::time::Instant::now();
        }
        assert_eq!(snapshot(state, 1, false).pixels, edited.pixels);
        for &(x, y) in &[(228, 15), (30, 45), (34, 48)] {
            assert_eq!(
                pixel(&edited, x, y),
                pixel(&original, x, y),
                "presentation leaked at {x},{y}"
            );
        }
        let zoom = snapshot(state, 2, false);
        assert_eq!((zoom.width, zoom.height), (480, 240));
        assert!(
            is_red(pixel(&zoom, 220, 116)),
            "scaled result lost the arrow"
        );
        assert!(!is_ink(pixel(&zoom, p.0 * 2, p.1 * 2)));
        assert_eq!(pixel(&zoom, 454, 30), pixel(&original, 227, 15));
        // On the crisp path every base pixel replicates exactly. Within a glyph box below
        // the arrow there must be antialiasing edges *inside* those 2×2 base-pixel cells.
        assert!(
            (64..83).any(|y| (70..165).any(|x| {
                let a = pixel(&zoom, x * 2, y * 2);
                let b = pixel(&zoom, x * 2 + 1, y * 2 + 1);
                a != b && (is_ink(a) || is_ink(b))
            })),
            "translated glyphs were not drawn at 2× density"
        );
        let tab = WPARAM(VK_TAB.0 as usize);
        assert!(translation_gesture::tab(hwnd, state, WM_KEYDOWN, tab));
        assert!(!edited_stamp.matches(&state.canvas.borrow(), None));
        let peek = snapshot(state, 1, true);
        assert_eq!(pixel(&peek, p.0, p.1), pixel(&original, p.0, p.1));
        assert!(is_red(pixel(&peek, 110, 58)), "peek is base-only");
        assert!(translation_gesture::tab(hwnd, state, WM_KEYUP, tab));
        assert!(edited_stamp.matches(&state.canvas.borrow(), None));
        assert_eq!(snapshot(state, 1, false).pixels, edited.pixels);
    }
}

#[test]
fn translation_visibility_and_user_edits_reuse_the_inpainted_base() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let doc = fixture::pin(false, false);
        let state = &doc.state;
        let cached = translation_layer::visible(&state.canvas.borrow(), None).unwrap();
        fixture::edit(&doc);
        let edited = translation_layer::visible(&state.canvas.borrow(), None).unwrap();
        assert!(edited.0.base.pixels.same_storage(&cached.0.base.pixels));
        assert!(!Arc::ptr_eq(&cached.0.identity, &edited.0.identity));
        for visible in [false, true] {
            state
                .extension_document
                .borrow_mut()
                .store
                .visibility(&[("neuro.official/text-translation.result", visible)])
                .unwrap();
            extension_overlay::sync(doc.window.0, state).unwrap();
            let shown = translation_layer::visible(&state.canvas.borrow(), None);
            assert_eq!(shown.as_ref(), visible.then_some(&edited));
        }
    }
}

#[test]
fn translation_export_resamples_preexisting_spotlight_without_reviving_source_ink() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let doc = fixture::pin(false, true);
        let state = &doc.state;
        let tab = WPARAM(VK_TAB.0 as usize);
        assert!(translation_gesture::tab(
            doc.window.0,
            state,
            WM_KEYDOWN,
            tab
        ));
        assert!(is_ink(pixel(&snapshot(state, 1, true), 38, 65)));
        assert!(translation_gesture::tab(doc.window.0, state, WM_KEYUP, tab));
        for density in [1, 2] {
            let png = snapshot(state, density, false);
            assert!(!is_ink(pixel(&png, 38 * density, 65 * density)));
        }
    }
}

pub(super) fn spotlight(editor: &mut crate::editor::Editor) {
    editor.set_spotlight_percent(0).unwrap();
    editor
        .begin(crate::editor::Tool::SpotRect, Point { x: 30., y: 8. })
        .unwrap();
    editor.extend(Point { x: 180., y: 38. }).unwrap();
    assert!(editor.commit());
    let original = fixture::base();
    let blur = crate::blur_image::BlurImage::prepare_spotlight(
        &original.pixels,
        fixture::SIZE,
        2.,
        None,
        || false,
    )
    .unwrap();
    assert!(editor.set_spotlight_blur(2, Some(blur)).unwrap());
}
