//! Verify the native editor's coordinate/commit contract and static OCR source boundary.
use super::{translation_inline_edit_preserves_ocr_digest_and_persists_tests as fixture, *};
use crate::{editor::Tool, viewport::Point};
use windows::Win32::UI::{
    Controls::EM_GETSEL, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::VK_RETURN,
};

fn point(x: f32, y: f32) -> LPARAM {
    LPARAM((u32::from(x.round() as u16) | (u32::from(y.round() as u16) << 16)) as isize)
}

unsafe fn emit(hwnd: HWND, message: u32, at: LPARAM) {
    SendMessageW(hwnd, message, None, Some(at));
}

unsafe fn observe_block(state: &State, position: usize) -> (String, crate::surface_text::Layout) {
    let c = state.canvas.borrow();
    let layer = c.translation.as_ref().unwrap();
    let item = &layer.render.0.blocks[position];
    let units = item.text.encode_utf16().collect();
    let layout = item
        .glyphs
        .draft(layer.blocks.items[position].lines, units)
        .unwrap();
    (item.text.clone(), layout)
}

#[test]
fn translation_edit_keeps_multiline_baselines_and_commits_the_same_layout() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let doc = fixture::pin(false, false);
        let hwnd = doc.window.0;
        let state = &doc.state;
        let initial = "第一行\n第二行\n第三行";
        translation_layer::change(hwnd, state, |table, blocks| {
            table.change(&blocks.key, 0, Some(initial.into()))
        })
        .unwrap();
        let (_, committed) = observe_block(state, 0);
        let dpi = GetDpiForWindow(hwnd).max(1) as f32 / 96.;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        fixture::toggle_edit_mode(&doc);
        for msg in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP] {
            emit(hwnd, msg, point(72. * dpi, 76. * dpi));
        }
        let (popup, edit) = translation_inline_edit::handles(state).unwrap();
        let (opened, origin) = translation_inline_edit::layout_for_test(state);
        assert_eq!(opened.text_for_test(), initial);
        assert_eq!(opened.line_count(), 3);
        for i in [0, 4, 8] {
            assert_eq!(
                opened.insertion_geometry(i).unwrap(),
                committed.insertion_geometry(i).unwrap()
            );
        }
        let mut screen = POINT::default();
        assert!(windows::Win32::Graphics::Gdi::ClientToScreen(edit, &mut screen).as_bool());
        assert!(windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut screen).as_bool());
        // The text origin includes exactly the renderer's one source-pixel inset.
        assert!((screen.x as f32 + origin[0] * dpi - 31. * dpi).abs() < 0.01);
        assert!((screen.y as f32 + origin[1] * dpi - 45. * dpi).abs() < 0.01);
        for (index, expected) in [(6, 7), (10, 12)] {
            let (layout, at) = translation_inline_edit::layout_for_test(state);
            let [x, y, h] = layout.insertion_geometry(index).unwrap();
            let hit = point((at[0] + x) * dpi, (at[1] + y + h / 2.) * dpi);
            emit(edit, WM_LBUTTONDOWN, hit);
            emit(edit, WM_LBUTTONUP, hit);
            let mut selected = 0u32;
            SendMessageW(
                edit,
                EM_GETSEL,
                Some(WPARAM((&mut selected as *mut u32) as usize)),
                None,
            );
            assert_eq!(
                selected, expected,
                "hit must address the displayed row, including CRLF"
            );
            let (after_click, after_origin) = translation_inline_edit::layout_for_test(state);
            assert_eq!(
                after_origin, origin,
                "caret movement must never scroll the draft"
            );
            assert_eq!(after_click.insertion_geometry(index).unwrap(), [x, y, h]);
        }
        SendMessageW(edit, WM_CHAR, Some(WPARAM('新' as usize)), None);
        let (draft, after_origin) = translation_inline_edit::layout_for_test(state);
        let expected = "第一行\n第二行\n第三新行";
        assert_eq!(
            GetWindowTextLengthW(edit),
            expected.replace('\n', "\r\n").encode_utf16().count() as i32,
            "native text store rejected typing on the last row"
        );
        assert_eq!(draft.text_for_test(), expected);
        assert_eq!(origin, after_origin);
        assert_eq!(
            observe_block(state, 0).0,
            initial,
            "draft must not enter the committed scene"
        );
        SendMessageW(edit, WM_KEYDOWN, Some(WPARAM(VK_RETURN.0 as usize)), None);
        let mut message = MSG::default();
        let done = translation_editor_window::DONE;
        assert!(PeekMessageW(&mut message, Some(hwnd), done, done, PM_REMOVE).as_bool());
        DispatchMessageW(&message);
        assert!(!IsWindow(Some(popup)).as_bool());
        let (saved, rendered) = observe_block(state, 0);
        assert_eq!(saved, expected);
        assert_eq!(rendered.size(), draft.size());
        for i in 0..=expected.encode_utf16().count() as u32 {
            assert_eq!(
                rendered.insertion_geometry(i).unwrap(),
                draft.insertion_geometry(i).unwrap()
            );
        }
        assert_eq!(observe_block(state, 1).0, fixture::OTHER);
    });
}

#[test]
fn translation_survives_rectangle_commit_undo_redo_but_not_privacy_effects() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let doc = fixture::pin(false, false);
        let hwnd = doc.window.0;
        let state = &doc.state;
        fixture::edit(&doc);
        let original = translation_layer::visible(&state.canvas.borrow(), None).unwrap();
        let stroke = |tool| {
            let mut c = state.canvas.borrow_mut();
            c.select_tool(tool);
            assert!(c.editor.begin(tool, Point { x: 28., y: 49. }).unwrap());
            assert!(c.editor.extend(Point { x: 205., y: 92. }).unwrap());
            assert!(c.editor.commit());
        };
        let before = state.extension_document.borrow().revision();
        stroke(Tool::Rectangle);
        for (step, expected) in [(0, 1), (1, 0), (2, 1)] {
            extension_overlay::sync(hwnd, state).unwrap();
            assert_eq!(state.extension_document.borrow().revision(), before);
            let c = state.canvas.borrow();
            assert_eq!(c.editor.elements().len(), expected);
            assert_eq!(translation_layer::visible(&c, None), Some(original.clone()));
            let layer = c.translation.as_ref().unwrap();
            assert_eq!(layer.render.0.blocks[0].text, fixture::AFTER);
            let owner = state.extension_document.borrow();
            assert!(crate::extension_visual::source_current(
                &owner.store,
                &owner.store.items()[1],
                before.unwrap(),
            ));
            assert_eq!(
                owner.translations.load(&layer.blocks.key).unwrap().edit(0),
                Some(fixture::AFTER)
            );
            drop(owner);
            drop(c);
            match step {
                0 => assert!(state.canvas.borrow_mut().editor.undo()),
                1 => assert!(state.canvas.borrow_mut().editor.redo()),
                _ => {}
            }
        }
        stroke(Tool::Mosaic);
        extension_overlay::sync(hwnd, state).unwrap();
        assert_eq!(
            state.extension_document.borrow().revision(),
            Some(before.unwrap() + 1)
        );
        assert!(translation_layer::visible(&state.canvas.borrow(), None).is_none());
    });
}
