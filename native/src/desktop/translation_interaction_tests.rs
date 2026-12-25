//! Exercise the real pin, its toolbar, and the owned editor on an isolated input desktop.
use super::{
    translation_hud as hud,
    translation_inline_edit_preserves_ocr_digest_and_persists_tests as fixture,
    translation_peek_and_wysiwyg_export_tests::glyph_pixels, *,
};
use windows::Win32::{
    Graphics::Gdi::ClientToScreen,
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{GetFocus, VK_F8, VK_RETURN, VK_TAB},
    },
};

unsafe fn property(state: &State, id: u16) -> HWND {
    let panel = neuro_mini_ui::property_window(state.tool_panel.get()).unwrap();
    assert!(IsWindowVisible(panel).as_bool());
    GetDlgItem(Some(panel), i32::from(id) * 4).unwrap()
}

unsafe fn click(hwnd: HWND, state: &State, id: u16) {
    let button = property(state, id);
    SendMessageW(button, BM_CLICK, None, None);
    let mut message = MSG::default();
    loop {
        assert!(
            PeekMessageW(
                &mut message,
                Some(hwnd),
                tool_panel::EXECUTE,
                tool_panel::EXECUTE,
                PM_REMOVE,
            )
            .as_bool(),
            "property {id} did not notify the pin"
        );
        let is_property = message.lParam.0 == neuro_mini_ui::PROPERTY;
        if is_property {
            assert_eq!(message.wParam.0, usize::from(id));
        }
        DispatchMessageW(&message);
        if is_property {
            break;
        }
    }
}

unsafe fn send_point(hwnd: HWND, msg: u32, x: u32, y: u32) {
    let dpi = GetDpiForWindow(hwnd).max(1);
    let lp = LPARAM((((y * dpi / 96) << 16) | (x * dpi / 96)) as isize);
    SendMessageW(hwnd, msg, None, Some(lp));
}

unsafe fn text(edit: HWND) -> String {
    let mut text = [0; 32];
    let n = GetWindowTextW(edit, &mut text) as usize;
    String::from_utf16(&text[..n]).unwrap()
}

#[test]
fn ctrl_e_blank_double_click_minifies_and_restores_without_stealing_edits() {
    use crate::editor::Tool;
    use otter_core::pin_interaction_policy::{
        PinDoubleClickAction as Action, PinInteractionPolicy,
    };
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let doc = fixture::pin(false, false);
        let hwnd = doc.window.0;
        let state = &doc.state;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        fixture::toggle_edit_mode(&doc);
        let strip = state.tool_panel.get();
        assert!(IsWindowVisible(strip).as_bool());
        assert_eq!(state.canvas.borrow().tool, Tool::Select);
        let revision = state.canvas.borrow().editor.revision();
        let mut p = POINT { x: 8, y: 8 };
        assert!(ClientToScreen(hwnd, &mut p).as_bool());
        let lp = LPARAM(p.x as u16 as isize | ((p.y as u16 as isize) << 16));
        let click = || {
            let hit = SendMessageW(hwnd, WM_NCHITTEST, None, Some(lp));
            assert_eq!(hit.0, HTCAPTION as isize);
            SendMessageW(
                hwnd,
                WM_NCLBUTTONDBLCLK,
                Some(WPARAM(hit.0 as usize)),
                Some(lp),
            );
        };
        for action in [
            Action::Close,
            Action::CopyAndClose,
            Action::None,
            Action::Minify,
        ] {
            state.pin_interaction.set(PinInteractionPolicy {
                double_click_action: action,
                ..Default::default()
            });
            click();
            assert!(IsWindow(Some(hwnd)).as_bool());
            assert!(state.copy_job.borrow().is_none());
            assert_eq!(
                state.canvas.borrow().minified.is_some(),
                action == Action::Minify,
                "{action:?}"
            );
        }
        assert!(!IsWindowVisible(strip).as_bool());
        click();
        assert!(state.canvas.borrow().minified.is_none());
        assert!(IsWindowVisible(strip).as_bool());
        assert_eq!(state.canvas.borrow().tool, Tool::Select);
        assert_eq!(state.canvas.borrow().editor.revision(), revision);
    });
}

#[test]
fn translation_double_click_opens_visible_editor_without_erasing_committed_glyphs() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let doc = fixture::pin(false, false);
        let hwnd = doc.window.0;
        let state = &doc.state;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        fixture::toggle_edit_mode(&doc);
        assert_ne!(GetClassLongW(hwnd, GCL_STYLE) & CS_DBLCLKS.0, 0);
        for msg in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            send_point(hwnd, msg, 72, 76);
        }
        assert!(translation_inline_edit::handles(state).is_none());
        assert_eq!(
            state.canvas.borrow().translation.as_ref().unwrap().target,
            Some(0)
        );
        let before = glyph_pixels(&doc, true);
        for (index, (rendered, backdrop)) in
            before.iter().zip(glyph_pixels(&doc, false)).enumerate()
        {
            assert_ne!(
                rendered, &backdrop,
                "block {index} must have visible ink before editing"
            );
        }
        for msg in [WM_LBUTTONDBLCLK, WM_LBUTTONUP] {
            send_point(hwnd, msg, 72, 76);
        }
        let (popup, edit) =
            translation_inline_edit::handles(state).expect("double-click must open the editor");
        assert_eq!(GetWindow(popup, GW_OWNER).unwrap(), hwnd);
        assert_eq!(GetParent(edit).unwrap(), popup);
        assert_eq!(GetFocus(), edit);
        assert!(IsWindowVisible(edit).as_bool());
        assert_eq!(
            WindowFromPoint({
                let dpi = GetDpiForWindow(hwnd).max(1) as i32;
                let mut point = POINT {
                    x: 72 * dpi / 96,
                    y: 76 * dpi / 96,
                };
                assert!(ClientToScreen(hwnd, &mut point).as_bool());
                point
            }),
            edit
        );
        assert_eq!(text(edit), fixture::BEFORE);
        SendMessageW(edit, WM_CHAR, Some(WPARAM('新' as usize)), None);
        let expected = "工人池新";
        assert_eq!(text(edit), expected);
        assert_eq!(
            glyph_pixels(&doc, true),
            before,
            "the native draft must not remove or alter committed glyphs"
        );
        SendMessageW(edit, WM_KEYDOWN, Some(WPARAM(VK_RETURN.0 as usize)), None);
        let mut message = MSG::default();
        let done = translation_editor_window::DONE;
        assert!(PeekMessageW(&mut message, Some(hwnd), done, done, PM_REMOVE).as_bool());
        DispatchMessageW(&message);
        assert!(!IsWindow(Some(popup)).as_bool());
        assert!(!IsWindow(Some(edit)).as_bool());
        let c = state.canvas.borrow();
        let blocks = &c.translation.as_ref().unwrap().render.0.blocks;
        assert_eq!(blocks[0].text, expected);
        assert_eq!(blocks[1].text, fixture::OTHER);
    });
}

#[test]
fn translation_hover_and_double_click_require_the_edit_strip() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use otter_core::pin_interaction_policy::{PinDoubleClickAction, PinInteractionPolicy};
        let _apartment = Apartment::new().unwrap();
        let doc = fixture::pin(false, false);
        let hwnd = doc.window.0;
        let state = &doc.state;
        // Keep the ordinary pin double-click from minimizing this fixture.
        state.pin_interaction.set(PinInteractionPolicy {
            double_click_action: PinDoubleClickAction::None,
            ..Default::default()
        });
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let target = || state.canvas.borrow().translation.as_ref().unwrap().target;
        let before = translation_layer::visible(&state.canvas.borrow(), None);
        assert!(before.is_some());
        for enabled in [false, true, false, true] {
            assert_eq!(IsWindowVisible(state.tool_panel.get()).as_bool(), enabled);
            assert_eq!(target(), None, "hover must not survive the mode change");
            let dpi = GetDpiForWindow(hwnd).max(1) as i32;
            let mut p = POINT {
                x: 72 * dpi / 96,
                y: 76 * dpi / 96,
            };
            assert!(ClientToScreen(hwnd, &mut p).as_bool());
            let screen = LPARAM((u32::from(p.x as u16) | (u32::from(p.y as u16) << 16)) as isize);
            let hit = SendMessageW(hwnd, WM_NCHITTEST, None, Some(screen));
            assert_eq!(hit.0, if enabled { HTCLIENT } else { HTCAPTION } as isize);
            send_point(hwnd, WM_MOUSEMOVE, 72, 76);
            assert_eq!(target(), enabled.then_some(0));
            send_point(hwnd, WM_MOUSEMOVE, 8, 8);
            assert_eq!(
                target(),
                None,
                "moving into empty image space must clear hover"
            );
            send_point(hwnd, WM_MOUSEMOVE, 72, 76);
            assert_eq!(target(), enabled.then_some(0));
            if !enabled {
                for msg in [WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP] {
                    send_point(hwnd, msg, 72, 76);
                }
                assert!(translation_inline_edit::handles(state).is_none());
            }
            assert_eq!(
                translation_layer::visible(&state.canvas.borrow(), None),
                before
            );
            fixture::toggle_edit_mode(&doc);
        }
    });
}

#[test]
fn translation_tab_retains_parameters_and_f8_and_external_controls_switch_preview() {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let doc = fixture::pin(false, false);
        let hwnd = doc.window.0;
        let state = &doc.state;
        let panel = state.tool_panel.get();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        tool_panel::prepare(panel, state).unwrap();
        let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
        assert!(neuro_mini_ui::property_anchor(panel, 53).is_none());
        let fields = hud::fields(&state.canvas.borrow());
        assert_eq!(
            fields.iter().map(|f| f.id).collect::<Vec<_>>(),
            [hud::MODE, hud::PEEK]
        );
        let mut pin = RECT::default();
        GetWindowRect(hwnd, &mut pin).unwrap();
        for field in fields {
            field.icon.unwrap().validate().unwrap();
            assert!(!field.label.is_empty());
            assert!(
                matches!(field.kind, neuro_mini_ui::PropertyKind::Action { value, .. } if value.is_empty())
            );
            let mut button = RECT::default();
            GetWindowRect(property(state, field.id), &mut button).unwrap();
            assert!(
                button.bottom <= pin.top
                    || button.top >= pin.bottom
                    || button.right <= pin.left
                    || button.left >= pin.right
            );
        }
        let translation_visible =
            || translation_layer::visible(&state.canvas.borrow(), None).is_some();
        assert!(translation_visible());
        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_TAB.0 as usize)), None);
        assert!(
            state.parameters_ui.toggle.get(),
            "Tab did not reach parameter dispatch"
        );
        assert!(translation_visible(), "Tab still peeks at original");
        for (msg, visible) in [(WM_KEYDOWN, false), (WM_KEYUP, true)] {
            SendMessageW(hwnd, msg, Some(WPARAM(VK_F8.0 as usize)), None);
            assert_eq!(translation_visible(), visible);
        }
        for visible in [false, true] {
            click(hwnd, state, hud::PEEK);
            assert_eq!(translation_visible(), visible);
        }
        click(hwnd, state, hud::MODE);
        let c = state.canvas.borrow();
        assert_eq!(
            c.translation.as_ref().unwrap().mode,
            translation_overrides::Mode::FrostedOverlay
        );
    });
}
