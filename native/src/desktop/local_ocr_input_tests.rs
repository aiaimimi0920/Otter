//! Native input tests on a private desktop; never publish to the system clipboard.
use super::*;
use otter_core::native_ocr_text::to_attachment_payload;
#[test]
fn offline_ocr_single_click_survives_message_settlement_and_commits() {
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
                codes: vec![],
                source_size: [ocr.source_width, ocr.source_height],
                visible: true,
                generation: next_generation(),
            }),
        });
        host::extension_overlay::sync(hwnd, s).unwrap();
        assert!(
            s.canvas.borrow().translation.is_none(),
            "idle indexing must not bake an edit layer"
        );
        let dpi = GetDpiForWindow(hwnd);
        let pos = LPARAM((((64 * dpi / 96) << 16) | (72 * dpi / 96)) as isize);
        let seq = GetClipboardSequenceNumber();
        for commit in [false, true] {
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(pos));
            SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
            assert!(host::translation_inline_edit::handles(s).is_some());
            host::translation_inline_edit::finish(hwnd, s, commit).unwrap();
            host::extension_overlay::sync(hwnd, s).unwrap();
            assert!(
                s.canvas.borrow().translation.is_none(),
                "discard untouched temporary layer"
            );
            assert!(s
                .extension_document
                .borrow()
                .translations
                .history_edits()
                .is_none());
            assert_eq!(GetClipboardSequenceNumber(), seq);
        }
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(pos));
        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
        let (_, edit) = host::translation_inline_edit::handles(s).expect("OCR editor");
        assert_eq!(GetFocus(), edit);
        assert!(!display_snapshot::ready(s));
        assert!(cached_payload(s).is_none());
        host::extension_overlay::sync(hwnd, s).unwrap();
        let caret = SendMessageW(edit, windows::Win32::UI::Controls::EM_GETSEL, None, None).0
            as usize
            & 65535;
        assert!((1..7).contains(&caret));
        let mut expected = String::from("Invoice");
        expected.insert(caret, '2');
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
            expected
        );
        assert!(s
            .extension_document
            .borrow()
            .translations
            .history_edits()
            .is_some());
        assert!(canvas.minified.is_none());
        drop(canvas);
        assert!(
            cached_payload(s).is_none(),
            "edits are not new OCR evidence"
        );

        // Use the actual window dispatch and capture the explicit copy in memory.
        // The second press can arrive as a double click on a fast re-selection.
        let select = |down, text: &str| {
            let v = host::extension_input::views(s).expect("committed OCR surface");
            let r = v.rects()[0];
            let at = |x: f32| {
                let px = |d: f32| (d * dpi as f32 / 96.).round() as isize;
                Some(LPARAM(px(x) | (px((r.top + r.bottom) / 2.) << 16)))
            };
            SendMessageW(hwnd, down, None, at(r.left + 1.));
            assert!(v.dragging(), "the row must not start a pin drag");
            SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(r.right + 3.));
            SendMessageW(hwnd, WM_LBUTTONUP, None, at(r.right + 3.));
            assert_eq!(v.selected_text().unwrap().as_deref(), Some(text));
            assert!(host::translation_inline_edit::handles(s).is_none());
            let copies = clipboard::capture_extension_copy(|| {
                let mut control = [0; 256];
                control[VK_CONTROL.0 as usize] = 0x80;
                SetKeyboardState(&control).unwrap();
                let handled =
                    host::extension_input::dispatch(hwnd, s, WM_KEYDOWN, WPARAM(0x43), LPARAM(0));
                SetKeyboardState(&[0; 256]).unwrap();
                assert!(handled.is_some());
            });
            assert_eq!(copies, [text.encode_utf16().chain([0]).collect::<Vec<_>>()]);
        };
        select(WM_LBUTTONDOWN, &expected);
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(pos));
        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
        let (_, edit) = host::translation_inline_edit::handles(s).expect("re-edit the same row");
        let end = expected.len();
        SendMessageW(
            edit,
            windows::Win32::UI::Controls::EM_SETSEL,
            Some(WPARAM(end)),
            Some(LPARAM(end as isize)),
        );
        SendMessageW(edit, WM_CHAR, Some(WPARAM(b'3' as usize)), None);
        host::translation_inline_edit::finish(hwnd, s, true).unwrap();
        host::extension_overlay::sync(hwnd, s).unwrap();
        let revised = format!("{expected}3");
        select(WM_LBUTTONDBLCLK, &revised);
        for (redo, text) in [
            (false, expected.as_str()),
            (false, "Invoice"),
            (true, &expected),
            (true, &revised),
        ] {
            assert!(host::pin_settings_history::step(hwnd, s, redo).unwrap());
            host::extension_overlay::sync(hwnd, s).unwrap();
            select(WM_LBUTTONDOWN, text);
        }
        let (_, masks) = host::extension_input::views(s)
            .unwrap()
            .ocr_selection()
            .unwrap()
            .unwrap();
        host::context_menu::selection::mask(hwnd, s, &masks).unwrap();
        assert!(!s.canvas.borrow().editor.elements().is_empty());
        assert!(host::extension_input::views(s).is_none_or(|v| v.rects().is_empty()));
        assert!(host::pin_settings_history::step(hwnd, s, false).unwrap());
        host::extension_overlay::sync(hwnd, s).unwrap();
        select(WM_LBUTTONDOWN, &revised);
        assert_eq!(GetClipboardSequenceNumber(), seq);
    });
}

unsafe fn two_row_pin() -> crate::desktop::document_window::DocumentWindow {
    use crate::desktop as host;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let image = host::image::Image {
        width: 420,
        height: 317,
        pixels: [240, 240, 240, 255].repeat(420 * 317).into(),
    };
    let ocr = OcrDocument {
        source_width: 420,
        source_height: 317,
        full_text: "First row\nSecond row".into(),
        lines: [("First row", 45.), ("Second row", 97.)]
            .into_iter()
            .map(|(text, top)| otter_core::native_ocr_text::LineBox {
                text: text.into(),
                left: 30.,
                top,
                width: 200.,
                height: 32.,
                words: vec![],
            })
            .collect(),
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
    s.canvas.borrow_mut().viewport = crate::viewport::Viewport {
        origin: Default::default(),
        scale: 1.,
    };
    let (_, proof) = Source::capture_document(s).unwrap();
    cache::install(
        s,
        s.canvas.borrow().editor.document_stamp(),
        &proof,
        &to_attachment_payload(&ocr),
        scene,
        None,
        vec![],
        [420, 317],
    );
    host::extension_overlay::sync(hwnd, s).unwrap();
    doc
}

#[test]
fn inactive_ocr_press_and_pristine_editor_drag_use_pin_selection_menu() {
    use crate::desktop::{
        self as host, context_menu::selection, pin_border_style::Accent, tool_panel::strip::focus,
        translation_inline_edit as edit,
    };
    use windows::Win32::{
        Graphics::Gdi::{ClientToScreen, ScreenToClient},
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    };
    host::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = host::Apartment::new().unwrap();
        SetKeyboardState(&[0; 256]).unwrap();
        let doc = two_row_pin();
        let other = two_row_pin();
        let hwnd = doc.window.0;
        let s = &doc.state;
        let pos = |target: HWND, x: i32| {
            let dpi = GetDpiForWindow(hwnd) as i32;
            let mut p = POINT {
                x: x * dpi / 96,
                y: 60 * dpi / 96,
            };
            ClientToScreen(hwnd, &mut p).ok().unwrap();
            ScreenToClient(target, &mut p).ok().unwrap();
            Some(LPARAM(p.x as u16 as isize | ((p.y as u16 as isize) << 16)))
        };
        let down = Some(WPARAM(1));
        let open = || {
            SendMessageW(hwnd, WM_LBUTTONDOWN, down, pos(hwnd, 72));
            SendMessageW(hwnd, WM_LBUTTONUP, None, pos(hwnd, 72));
            let (_, input) = edit::handles(s).expect("single click must keep caret editing");
            assert_eq!(GetFocus(), input);
            input
        };
        let complete = || {
            assert_eq!(GetActiveWindow(), hwnd);
            assert_eq!(GetFocus(), hwnd);
            assert_eq!(GetCapture(), hwnd);
            assert_eq!(focus::accent(hwnd), Accent::Editing);
            assert_ne!(focus::accent(other.window.0), Accent::Editing);
            SendMessageW(hwnd, WM_LBUTTONUP, None, pos(hwnd, 222));
            assert!(edit::handles(s).is_none());
            assert!(display_snapshot::ready(s), "the pin menu must be available");
            let right = pos(hwnd, 72);
            SendMessageW(hwnd, WM_RBUTTONDOWN, None, right);
            assert!(selection::preserve(hwnd, s, right.unwrap(), false));
            let v = host::extension_input::views(s).unwrap();
            let (text, _) = v.ocr_selection().unwrap().expect("pin selection");
            assert_eq!(text, "First row");
            let menu = selection::selection_items(&text, false).unwrap();
            assert!(menu
                .iter()
                .any(|i| i.label == crate::ui_text::text("pin-ocr-translate")));
        };
        let _ = SetActiveWindow(other.window.0);
        let _ = SetFocus(None);
        SendMessageW(hwnd, WM_MOUSEMOVE, None, pos(hwnd, 32));
        assert_eq!(GetActiveWindow(), other.window.0);
        assert!(GetFocus().is_invalid());
        SendMessageW(hwnd, WM_LBUTTONDOWN, down, pos(hwnd, 32));
        assert_eq!(
            GetFocus(),
            hwnd,
            "activation must not consume the first press"
        );
        SendMessageW(hwnd, WM_MOUSEMOVE, down, pos(hwnd, 222));
        complete();

        // A pending blur can leave the old EDIT on top of a deactivated pin.
        let input = open();
        let _ = SetFocus(Some(other.window.0));
        let activation = LPARAM(((WM_LBUTTONDOWN << 16) | HTCLIENT as u32) as isize);
        assert_eq!(
            SendMessageW(input, WM_MOUSEACTIVATE, None, Some(activation)).0,
            MA_NOACTIVATE as isize
        );
        SendMessageW(input, WM_LBUTTONDOWN, down, pos(input, 32));
        assert_eq!(GetCapture(), hwnd);
        SendMessageW(hwnd, WM_MOUSEMOVE, down, pos(hwnd, 222));
        complete();

        let input = open();
        SendMessageW(input, WM_LBUTTONDOWN, down, pos(input, 32));
        assert_eq!(GetCapture(), input);
        SendMessageW(input, WM_MOUSEMOVE, down, pos(input, 222));
        complete();

        // Once modified, a draft must remain editable and own its selection.
        let input = open();
        SendMessageW(input, WM_CHAR, Some(WPARAM(b'Z' as usize)), None);
        SendMessageW(input, WM_LBUTTONDOWN, down, pos(input, 32));
        SendMessageW(input, WM_MOUSEMOVE, down, pos(input, 222));
        assert_eq!(GetCapture(), input);
        SendMessageW(input, WM_LBUTTONUP, None, pos(input, 222));
        assert_eq!(GetFocus(), input);
        edit::finish(hwnd, s, false).unwrap();
    });
}

#[test]
fn ocr_selection_multiline_preserves_right_click_and_masks_in_one_undo() {
    use crate::desktop as host;
    use windows::Win32::UI::{
        HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*,
    };
    host::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = host::Apartment::new().unwrap();
        SetKeyboardState(&[0; 256]).unwrap();
        let doc = two_row_pin();
        let hwnd = doc.window.0;
        let s = &doc.state;
        let dpi = GetDpiForWindow(hwnd) as f32;
        let pos = |x: f32, y: f32| {
            Some(LPARAM(
                ((x * dpi / 96.).round() as isize) | (((y * dpi / 96.).round() as isize) << 16),
            ))
        };
        let v = host::extension_input::views(s).unwrap();
        for (end, rows) in [(60., 1), (112., 2)] {
            let copies = clipboard::capture_extension_copy(|| {
                SendMessageW(hwnd, WM_LBUTTONDOWN, None, pos(32., 60.));
                SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), pos(222., end));
                SendMessageW(hwnd, WM_LBUTTONUP, None, pos(222., end));
            });
            assert!(copies.is_empty());
            let (text, rects) = v.ocr_selection().unwrap().expect("completed OCR selection");
            assert_eq!(text.lines().count(), rows, "{text}");
            assert!(text.starts_with("First"));
            assert!(rects.len() >= rows);
            let first = rects[0];
            SendMessageW(
                hwnd,
                WM_RBUTTONDOWN,
                None,
                pos(first.left - 3., first.top + 4.),
            );
            assert_eq!(v.selected_text().unwrap(), Some(text.clone()));
            assert!(!host::extension_commands::selection::available(s, &text));
            if rows == 1 {
                SendMessageW(hwnd, WM_RBUTTONDOWN, None, pos(300., 160.));
                assert!(v.selected_text().unwrap().is_none());
            } else {
                assert!(text.contains("Second"));
                host::context_menu::selection::mask(hwnd, s, &rects).unwrap();
                let mut c = s.canvas.borrow_mut();
                assert_eq!(c.editor.elements().len(), rects.len());
                assert!(c.editor.undo());
                assert!(c.editor.elements().is_empty());
            }
        }
    });
}

#[test]
fn local_ocr_offline_translation_preserves_pin_and_offers_connection() {
    use crate::desktop as d;
    use windows::Win32::UI::WindowsAndMessaging::*;
    d::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = d::Apartment::new().unwrap();
        let image = d::translation_inline_edit_preserves_ocr_digest_and_persists_tests::base();
        let doc = d::document_window::DocumentWindow::create(
            d::workspace_window_fixture::register(),
            State::new(Some(image.clone()), true).unwrap(),
            false,
        )
        .unwrap();
        let hwnd = doc.window.0;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        d::extension_overlay::translate_capture(hwnd, &doc.state);
        assert_eq!(
            silent_capture_toast::test_title(),
            crate::ui_text::text("toast-translate-pin-kept")
        );
        let (_, action) = silent_capture_toast::hide_and_clear(false);
        silent_capture_toast::shutdown();
        assert!(matches!(action, silent_capture_toast::Action::LoomSettings));
        assert!(doc.is_alive() && IsWindowVisible(hwnd).as_bool());
        let c = doc.state.canvas.borrow();
        assert!(c.pinned && c.image.as_ref().unwrap().pixels.same_storage(&image.pixels));
    });
}
