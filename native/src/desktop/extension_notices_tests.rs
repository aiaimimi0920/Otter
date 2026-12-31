//! Actual consumption of Otter notice budgets/revocation; theme scrolling/HWND reclamation does not own business scopes.
use super::*;
use windows::core::w;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetWindowRect, IsWindow, IsWindowVisible, SendMessageW, ShowWindow,
    SW_SHOWNOACTIVATE, WINDOW_EX_STYLE, WM_KEYDOWN, WS_POPUP,
};
#[test]
fn application_consumer_keeps_newest_eight_and_revocation_reflows_the_same_stack() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = super::super::Apartment::new().unwrap();
        let owner = super::super::Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("Otter notice fixture"),
                WS_POPUP,
                100,
                200,
                640,
                480,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        {
            let _ = ShowWindow(owner.0, SW_SHOWNOACTIVATE);
            check_pointer_cards(owner.0);
        }
        let state = State::new(None, true).unwrap();
        state.extensions.borrow_mut().snapshot = Some(std::sync::Arc::new(
            crate::loom_extension_snapshot::Snapshot::parse(
                &serde_json::to_vec(&crate::extension_visual::tests::catalog_value()).unwrap(),
            )
            .unwrap(),
        ));
        show(owner.0, &state, None, "原宿主消息", "示例").unwrap();
        let removed = state.extension_notices.borrow().entries[0]
            .notice
            .window()
            .unwrap();
        for _ in 0..8 {
            show(owner.0, &state, Some("scope:ocr"), "识别完成", "示例结果").unwrap();
        }
        let root = state
            .extension_notices
            .borrow()
            .stack
            .as_ref()
            .unwrap()
            .window()
            .unwrap();
        assert!(!IsWindow(Some(removed)).as_bool());
        assert_eq!(state.extension_notices.borrow().entries.len(), 8);
        let mut data = crate::extension_visual::tests::catalog_value();
        data["plugins"][0]["trustStatus"] = "unsigned_developer".into();
        state.extensions.borrow_mut().snapshot = Some(std::sync::Arc::new(
            crate::loom_extension_snapshot::Snapshot::parse(&serde_json::to_vec(&data).unwrap())
                .unwrap(),
        ));
        sync(&state).unwrap();
        assert_eq!(state.extension_notices.borrow().entries.len(), 8);
        let oldest = state.extension_notices.borrow().entries[7]
            .notice
            .window()
            .unwrap();
        let newest = state.extension_notices.borrow().entries[0]
            .notice
            .window()
            .unwrap();
        let mut a = windows::Win32::Foundation::RECT::default();
        let mut b = a;
        GetWindowRect(oldest, &mut a).unwrap();
        GetWindowRect(newest, &mut b).unwrap();
        assert!(a.top > b.top);
        SendMessageW(
            newest,
            WM_KEYDOWN,
            Some(windows::Win32::Foundation::WPARAM(13)),
            None,
        );
        sync(&state).unwrap();
        assert_eq!(state.extension_notices.borrow().entries.len(), 7);
        assert_eq!(
            state
                .extension_notices
                .borrow()
                .stack
                .as_ref()
                .unwrap()
                .window(),
            Some(root)
        );
        data["plugins"][0]["trustStatus"] = "revoked".into();
        state.extensions.borrow_mut().snapshot = Some(std::sync::Arc::new(
            crate::loom_extension_snapshot::Snapshot::parse(&serde_json::to_vec(&data).unwrap())
                .unwrap(),
        ));
        sync(&state).unwrap();
        assert!(state.extension_notices.borrow().entries.is_empty());
        assert!(!IsWindow(Some(oldest)).as_bool());
        assert!(!IsWindowVisible(root).as_bool());
        show(owner.0, &state, None, "仍可显示本地错误", "示例").unwrap();
        state.extensions.borrow_mut().snapshot = None;
        sync(&state).unwrap();
        assert_eq!(state.extension_notices.borrow().entries.len(), 1);
        let card = state.extension_notices.borrow().entries[0]
            .notice
            .window()
            .unwrap();
        drop(owner);
        assert!(!IsWindow(Some(card)).as_bool());
        sync(&state).unwrap();
        assert!(state.extension_notices.borrow().entries.is_empty());
    });
}

unsafe fn check_pointer_cards(owner: HWND) {
    use crate::desktop::{
        loom_mcp_pointer_prompt::PointerNotice, modal_bitmap_fixture as bitmap, strip_theme,
    };
    use neuro_mini_ui::theme::{Feedback, Graphite, Preference};
    use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
    let _language = bitmap::access_language();
    let state = State::new(None, true).unwrap();
    let focus = GetFocus();
    for receipt in [
        PointerNotice::Copied,
        PointerNotice::NotCopied,
        PointerNotice::Failed,
    ] {
        receipt.show(owner, &state).unwrap();
    }
    // Replacing an image acknowledgment must leave the text-copy acknowledgment intact.
    clear_image_receipt(&state);
    assert_eq!(state.extension_notices.borrow().live_unscoped_count(), 3);
    let cards: Vec<_> = state
        .extension_notices
        .borrow()
        .entries
        .iter()
        .rev()
        .map(|e| e.notice.window().unwrap())
        .collect();
    for (mode, theme, suffix) in [
        (Preference::Light, Graphite::Light, "light"),
        (Preference::Dark, Graphite::Dark, "dark"),
    ] {
        strip_theme::publish(mode);
        let c = theme.colors();
        for (&h, (name, ink)) in cards.iter().zip([
            ("copied", Feedback::Success.ink(theme)),
            ("not-copied", c.accent),
            ("failed", Feedback::Danger.ink(theme)),
        ]) {
            let (r, rgb) = bitmap::client_rgb(h);
            assert!(
                rgb.chunks_exact(3)
                    .any(|p| p == &c.panel.to_be_bytes()[1..]),
                "{name}-{suffix}: missing panel"
            );
            if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
                bitmap::save(&dir, &format!("pointer-{name}-{suffix}"), c.panel, r, &rgb);
            }
            // The leading mark is anti-aliased; never accept a matching color elsewhere in the card.
            let marked = rgb.chunks_exact(r.right as usize * 3).any(|row| {
                row.chunks_exact(3).take(r.right as usize / 6).any(|p| {
                    p.iter()
                        .zip(&ink.to_be_bytes()[1..])
                        .all(|(a, b)| a.abs_diff(*b) < 12)
                })
            });
            assert!(marked, "{name}-{suffix}: missing mark {ink:06X}");
        }
        assert_eq!(GetFocus(), focus);
    }
}
