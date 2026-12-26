//! Unit tests for unified offline OCR + `rxing` QR/barcode decoding (no extra buttons).
use super::*;
use crate::desktop::image::Image;
use otter_core::native_ocr_text::to_attachment_payload;
use std::sync::atomic::AtomicBool;

#[cfg(any(not(feature = "scoped-tests"), feature = "test-loom"))]
#[test]
fn ocr_surface_double_click_edits_the_visible_chinese_line() {
    use crate::desktop::{
        self as host, translation_inline_edit_preserves_ocr_digest_and_persists_tests as fixture,
    };
    use windows::Win32::{
        Graphics::Gdi::ClientToScreen,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    };
    host::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = host::Apartment::new().unwrap();
        let rows = [
            ("暂不支持预览二进制文件", 67., 159., 266., 28.),
            ("请在其他应用中打开此文件查看", 63., 205., 273., 21.),
        ];
        for (source, second, row) in [
            ("offline", WM_LBUTTONDBLCLK, 0),
            ("attachment", WM_LBUTTONDBLCLK, 1),
            ("split", WM_LBUTTONDOWN, 1),
            ("switch", WM_LBUTTONDOWN, 0),
        ] {
            SetKeyboardState(&[0; 256]).unwrap();
            let mut pixels = [24, 24, 24, 255].repeat(420 * 317);
            let inks = [[255, 255, 255], [173, 174, 175]];
            for (i, &(_, x, y, w, h)) in rows.iter().enumerate() {
                let [r, g, b] = inks[i];
                for yy in y as usize + 2..(y + h) as usize - 2 {
                    for xx in x as usize + 1..(x + w) as usize - 1 {
                        if xx % 5 < 2 - i {
                            let p = (yy * 420 + xx) * 4;
                            pixels[p..p + 3].copy_from_slice(&[b, g, r]);
                        }
                    }
                }
            }
            let image = Image {
                width: 420,
                height: 317,
                pixels: pixels.into(),
            };
            let ocr = OcrDocument {
                source_width: image.width,
                source_height: image.height,
                full_text: format!("{}\n{}", rows[0].0, rows[1].0),
                lines: rows
                    .iter()
                    .map(
                        |&(text, left, top, width, height)| otter_core::native_ocr_text::LineBox {
                            text: text.into(),
                            left,
                            top,
                            width,
                            height,
                            words: vec![],
                        },
                    )
                    .collect(),
            };
            let scene = otter_core::native_ocr_scene::build_surface_scene(&ocr, &image.pixels);
            let original_pixels = image.pixels.clone();
            let mut payload = to_attachment_payload(&ocr);
            let doc = host::document_window::DocumentWindow::create(
                host::workspace_window_fixture::register(),
                State::new(Some(image), true).unwrap(),
                false,
            )
            .unwrap();
            let hwnd = doc.window.0;
            let s = &doc.state;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            fixture::toggle_edit_mode(&doc);
            host::edit_mode::execute(hwnd, s, true).unwrap();
            if source == "attachment" {
                let catalog = crate::extension_visual::tests::clickable_ocr_catalog();
                s.extensions.borrow_mut().snapshot = Some(std::sync::Arc::new(
                    crate::loom_extension_snapshot::Snapshot::parse(
                        &serde_json::to_vec(&catalog).unwrap(),
                    )
                    .unwrap(),
                ));
                let mut a = crate::unit_attachment_store::tests::attachment();
                payload["surfaceScene"] = scene;
                for block in payload["surfaceScene"]["children"].as_array_mut().unwrap() {
                    block["events"] = serde_json::json!({"click":"neuro.official/ocr.copy-block"});
                }
                a["payloadDigest"] = crate::unit_attachment_json::digest(&payload).into();
                a["payload"] = payload;
                a["overlayVisible"] = true.into();
                *s.extension_document.borrow_mut() = host::extension_document::Owner::restore(
                    crate::unit_attachment_store::tests::store(vec![a]),
                    None,
                );
                host::extension_overlay::sync(hwnd, s).unwrap();
            } else {
                let (_, evidence) = Source::capture_document(s).unwrap();
                *s.local_ocr.borrow_mut() = Some(Cached {
                    stamp: s.canvas.borrow().editor.document_stamp(),
                    snap: SnapGeometry::from_document(&ocr),
                    text: Some(TextCache {
                        evidence,
                        digest: host::local_ocr_inline::payload_digest(&payload).unwrap(),
                        payload,
                        scene,
                        visible: false,
                        generation: next_generation(),
                    }),
                });
                assert!(toggle_overlay(hwnd, s));
            }
            for (turn, index) in [row, 1 - row, row].into_iter().enumerate() {
                let (original, x, y, _, h) = rows[index];
                let text = if turn == 2 {
                    format!("{original}新")
                } else {
                    original.to_owned()
                };
                let mut point = POINT {
                    x: x as i32 + 52,
                    y: (y + h * 0.5) as i32,
                };
                let pos = LPARAM((point.x | point.y << 16) as isize);
                assert!(ClientToScreen(hwnd, &mut point).as_bool());
                let screen = LPARAM((point.x as u16 as isize) | ((point.y as u16 as isize) << 16));
                if source == "attachment" && turn == 0 {
                    SendMessageW(hwnd, WM_LBUTTONDBLCLK, None, Some(pos));
                    let (_, edit) =
                        host::translation_inline_edit::handles(s).expect("draft editor");
                    SendMessageW(edit, WM_CHAR, Some(WPARAM('弃' as usize)), None);
                    host::translation_inline_edit::finish(hwnd, s, false).unwrap();
                    host::extension_overlay::sync(hwnd, s).unwrap();
                    assert!(s.canvas.borrow().translation.is_none());
                    assert!(s.extension_document.borrow().translations.is_empty());
                }
                let copied = clipboard::capture_extension_copy(|| {
                    for (step, msg) in [
                        WM_MOUSEMOVE,
                        WM_LBUTTONDOWN,
                        WM_LBUTTONUP,
                        second,
                        WM_LBUTTONUP,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) {
                            assert_eq!(
                                SendMessageW(hwnd, WM_NCHITTEST, None, Some(screen)).0,
                                HTCLIENT as isize,
                                "{source}: turn {turn}, row {index}"
                            );
                        }
                        SendMessageW(hwnd, msg, None, Some(pos));
                        host::extension_overlay::sync(hwnd, s).unwrap();
                        if step == 2 {
                            assert!(
                                host::translation_inline_edit::handles(s).is_none(),
                                "{source}: single click"
                            );
                        }
                    }
                });
                if turn < 2 {
                    assert_eq!(
                        copied.first(),
                        Some(&text.encode_utf16().chain([0]).collect::<Vec<_>>()),
                        "{source}"
                    );
                    assert_eq!(copied.len(), 1, "{source}");
                } else {
                    assert!(copied.is_empty(), "{source}: stale copy on turn {turn}");
                }
                let (_, edit) = host::translation_inline_edit::handles(s).unwrap_or_else(|| {
                    panic!("{source}: missing OCR editor on turn {turn}, row {index}")
                });
                assert_eq!(GetFocus(), edit, "{source}");
                assert_eq!(WindowFromPoint(point), edit, "{source}");
                let mut buf = [0; 64];
                let n = GetWindowTextW(edit, &mut buf);
                assert_eq!(
                    String::from_utf16(&buf[..n as usize]).unwrap(),
                    text,
                    "{source}"
                );
                let (opened, _) = host::translation_inline_edit::layout_for_test(s);
                let end = original.encode_utf16().count() as u32;
                if turn < 2 {
                    let cover = GetWindow(edit, GW_CHILD).unwrap();
                    let mut rc = RECT::default();
                    GetClientRect(cover, &mut rc).unwrap();
                    // At native scale the redirected EDIT must show the exact
                    // synthetic stripes, not a similar-looking font or paper.
                    if rc.bottom == h as i32 && rc.right >= rows[index].3 as i32 {
                        let bitmap = crate::software_dib::Bitmap::new(
                            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                                width: rc.right as u32,
                                height: rc.bottom as u32,
                            },
                        )
                        .unwrap();
                        SendMessageW(
                            cover,
                            WM_PRINTCLIENT,
                            Some(WPARAM(bitmap.dc().0 as usize)),
                            None,
                        );
                        windows::Win32::Graphics::Gdi::GdiFlush().ok().unwrap();
                        let pixels = bitmap.pixels();
                        for yy in 0..h as usize {
                            let start = ((y as usize + yy) * 420 + x as usize) * 4;
                            for xx in 0..rows[index].3 as usize - 2 {
                                let p = yy * rc.right as usize + xx;
                                let src = start + xx * 4;
                                assert_eq!(
                                    &pixels[p][..3],
                                    &original_pixels[src..src + 3],
                                    "{source}: row {index} at {xx},{yy}"
                                );
                            }
                        }
                    }
                    let left = opened.insertion_geometry(0).unwrap()[0];
                    let right = opened.insertion_geometry(end).unwrap()[0];
                    assert!(
                        left < 2. && right > rows[index].3 as f32 * 0.94,
                        "{source}: source line {index} compressed to {left}..{right}"
                    );
                }
                SendMessageW(edit, WM_CHAR, Some(WPARAM('新' as usize)), None);
                let (draft, _) = host::translation_inline_edit::layout_for_test(s);
                assert_eq!(
                    draft.insertion_geometry(end).unwrap(),
                    opened.insertion_geometry(end).unwrap(),
                    "{source}: appending must not move the original line"
                );
                if source == "switch" && turn == 0 {
                    // Double-click the next row directly, without a separate Enter.
                    continue;
                }
                host::translation_inline_edit::finish(hwnd, s, true).unwrap();
                host::extension_overlay::sync(hwnd, s).unwrap();
                {
                    let canvas = s.canvas.borrow();
                    let render = &canvas.translation.as_ref().unwrap().render.0;
                    let theme = render.theme(index);
                    assert_eq!(theme.ink, inks[index]);
                    assert_eq!(theme.paper, [24; 3]);
                    let block = &render.blocks[index];
                    assert!(
                        render.base.pixels.same_storage(&original_pixels),
                        "{source}: appending must preserve both source rows"
                    );
                    let visible = block.glyphs.occupied_rect();
                    assert!(visible.width > rows[index].3 as usize);
                    assert!(
                        visible.right() < 420,
                        "blank margin must not become a hit target"
                    );
                    let baked = block
                        .glyphs
                        .draft(1, block.text.encode_utf16().collect())
                        .unwrap();
                    for i in 0..=end + 1 {
                        assert_eq!(
                            baked.insertion_geometry(i).unwrap(),
                            draft.insertion_geometry(i).unwrap()
                        );
                    }
                }
                assert!(
                    s.canvas
                        .borrow()
                        .translation
                        .as_ref()
                        .unwrap()
                        .render
                        .0
                        .blocks
                        .iter()
                        .any(|b| b.text == format!("{text}新")),
                    "{source}"
                );
                assert!(s.canvas.borrow().minified.is_none());
                let saved = s
                    .extension_document
                    .borrow()
                    .translations
                    .local_blocks([420, 317])
                    .unwrap();
                assert_eq!(
                    saved.items.len(),
                    (turn + 1).min(2),
                    "{source}: only changed rows belong in the document"
                );
                let views = host::extension_input::views(s).unwrap();
                assert_eq!(
                    views.rects().len(),
                    usize::from(turn == 0),
                    "{source}: untouched rows"
                );
                assert!(views.hit([x as f32 + 52., (y + h * 0.5) as f32]).is_none());
                assert!(host::pin_egress_shortcuts::overlays_composited(s));
            }
        }
    });
}

#[cfg(any(not(feature = "scoped-tests"), feature = "test-loom"))]
#[test]
fn offline_ocr_double_click_survives_message_settlement_and_commits() {
    use crate::desktop::{
        self as host, translation_inline_edit_preserves_ocr_digest_and_persists_tests as fixture,
    };
    use windows::Win32::UI::{
        HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*,
    };
    host::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = host::Apartment::new().unwrap();
        SetKeyboardState(&[0; 256]).unwrap();
        let image = fixture::base();
        let ocr = OcrDocument {
            source_width: image.width,
            source_height: image.height,
            full_text: "Invoice".into(),
            lines: vec![otter_core::native_ocr_text::LineBox {
                text: "Invoice".into(),
                left: 30.,
                top: 44.,
                width: 165.,
                height: 46.,
                words: vec![],
            }],
        };
        let scene = otter_core::native_ocr_scene::build_surface_scene(&ocr, &image.pixels);
        let doc = host::document_window::DocumentWindow::create(
            host::workspace_window_fixture::register(),
            State::new(Some(image), true).unwrap(),
            false,
        )
        .unwrap();
        let hwnd = doc.window.0;
        let s = &doc.state;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        fixture::toggle_edit_mode(&doc);
        s.canvas.borrow_mut().viewport = crate::viewport::Viewport {
            origin: Default::default(),
            scale: 1.,
        };
        let (_, evidence) = Source::capture_document(s).unwrap();
        let payload = to_attachment_payload(&ocr);
        *s.local_ocr.borrow_mut() = Some(Cached {
            stamp: s.canvas.borrow().editor.document_stamp(),
            snap: SnapGeometry::from_document(&ocr),
            text: Some(TextCache {
                evidence,
                digest: host::local_ocr_inline::payload_digest(&payload).unwrap(),
                payload,
                scene,
                visible: false,
                generation: next_generation(),
            }),
        });
        assert!(toggle_overlay(hwnd, s));
        let dpi = GetDpiForWindow(hwnd);
        let pos = LPARAM((((64 * dpi / 96) << 16) | (72 * dpi / 96)) as isize);
        // The first single click copies to the system clipboard. Start at the native double click.
        SendMessageW(hwnd, WM_LBUTTONDBLCLK, None, Some(pos));
        let (_, edit) = host::translation_inline_edit::handles(s).expect("OCR editor");
        assert_eq!(GetFocus(), edit);
        assert!(!display_snapshot::ready(s));
        assert!(cached_payload(s).is_none());
        host::extension_overlay::sync(hwnd, s).unwrap();
        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
        assert!(
            IsWindowVisible(edit).as_bool(),
            "settlement dismissed the OCR editor"
        );
        SendMessageW(edit, WM_CHAR, Some(WPARAM('2' as usize)), None);
        SendMessageW(edit, WM_KEYDOWN, Some(WPARAM(VK_RETURN.0 as usize)), None);
        let mut m = MSG::default();
        let done = host::translation_editor_window::DONE;
        assert!(PeekMessageW(&mut m, Some(hwnd), done, done, PM_REMOVE).as_bool());
        DispatchMessageW(&m);
        host::extension_overlay::sync(hwnd, s).unwrap();
        assert!(host::translation_inline_edit::handles(s).is_none());
        let canvas = s.canvas.borrow();
        assert_eq!(
            canvas.translation.as_ref().unwrap().render.0.blocks[0].text,
            "Invoice2"
        );
        assert!(s
            .extension_document
            .borrow()
            .translations
            .history_edits()
            .is_some());
        assert!(canvas.minified.is_none());
    });
}

#[test]
fn unified_offline_pass_emits_qr_text_and_inert_overlay_cards() {
    let payload = "https://example.invalid/pure-qr";
    let (w, h, pixels) = crate::native_barcode::tests::render_qr_pbgra(payload, 6, 24);
    let cancel = AtomicBool::new(false);
    let (mut doc, scene, codes) = run_unified_offline(w, h, &pixels, false, &cancel).unwrap();
    let incomplete = to_attachment_payload(&doc)["incomplete"].clone();
    let combined = combined_payload(&mut doc, &codes);
    assert_eq!(combined["incomplete"], incomplete);
    assert_eq!(combined["fullText"], doc.full_text);
    assert_eq!(combined["codes"][0]["inertUri"], true);
    assert!(codes.iter().any(|c| c.text == payload));
    assert!(doc.full_text.contains(payload));
    let children = scene["children"].as_array().expect("scene children");
    let card = children
        .iter()
        .find(|n| {
            n["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("ocr-code-"))
        })
        .expect("missing inert qr overlay card");
    assert!(card.get("events").is_none());
    assert_eq!(card["children"][0]["props"]["selectable"], true);
    assert!(card["children"][0].get("events").is_none());
    assert!(card["children"][0]["props"]["text"]
        .as_str()
        .unwrap()
        .contains(payload));

    // Confirm silent_ocr_job's default offline runner returns decoded QR text too.
    let img = Image {
        width: w,
        height: h,
        pixels: pixels.into(),
    };
    let text = super::super::silent_ocr_job::default_native_ocr(&img, false, &cancel)
        .unwrap()
        .expect("silent ocr should include QR text");
    assert!(text.contains(payload));
}

#[test]
fn committed_ink_retires_ocr_text_but_preserves_snap_geometry() {
    use crate::{editor::Tool, viewport::Point};
    let state = State::new(
        Some(crate::image_decode::Image {
            width: 64,
            height: 64,
            pixels: [17, 255, 0, 255].repeat(64 * 64).into(),
        }),
        true,
    )
    .unwrap();
    let (_, evidence) = Source::capture_document(&state).unwrap();
    let doc = OcrDocument {
        source_width: 64,
        source_height: 64,
        full_text: "stale".into(),
        lines: vec![otter_core::native_ocr_text::LineBox {
            text: "stale".into(),
            left: 1.,
            top: 2.,
            width: 25.,
            height: 12.,
            words: Vec::new(),
        }],
    };
    *state.local_ocr.borrow_mut() = Some(Cached {
        stamp: state.canvas.borrow().editor.document_stamp(),
        snap: SnapGeometry::from_document(&doc),
        text: Some(TextCache {
            evidence,
            payload: to_attachment_payload(&doc),
            digest: "test-digest".into(),
            scene: Value::Null,
            visible: true,
            generation: 1,
        }),
    });
    assert!(cached_payload(&state).is_some());
    assert_eq!(overlay_token(&state), Some(1));
    {
        let mut c = state.canvas.borrow_mut();
        c.editor
            .begin(Tool::Rectangle, Point { x: 2., y: 2. })
            .unwrap();
        c.editor.extend(Point { x: 25., y: 25. }).unwrap();
        assert!(c.editor.commit());
    }
    assert!(cached_payload(&state).is_none() && overlay_token(&state).is_none());
    assert!(cached_snap_geometry(&state, &state.canvas.borrow().editor).is_some());
}
