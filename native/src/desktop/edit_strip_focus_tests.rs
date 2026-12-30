//! Check the two independent HWNDs, not just the symbolic focus model.
use super::*;

#[test]
fn selection_follows_the_owner_even_with_both_strips_hidden() {
    use crate::desktop::pin_border_style::Accent;
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let a = Fixture::with_visibility(true);
        let b = Fixture::with_visibility(true);
        for f in [&a, &b] {
            let _ = ShowWindow(f.owner.0, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(f.panel.0, SW_HIDE);
        }
        for (selected, other) in [(&a, &b), (&b, &a)] {
            SendMessageW(
                selected.owner.0,
                WM_ACTIVATE,
                Some(WPARAM(WA_CLICKACTIVE as usize)),
                None,
            );
            assert_eq!(focus::accent(selected.owner.0), Accent::Editing);
            assert_ne!(focus::accent(other.owner.0), Accent::Editing);
            assert!(!IsWindowVisible(selected.panel.0).as_bool());
            let _ = ShowWindow(selected.panel.0, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(selected.panel.0, SW_HIDE);
            assert_eq!(focus::accent(selected.owner.0), Accent::Editing);
        }
        SendMessageW(
            b.owner.0,
            WM_ACTIVATE,
            Some(WPARAM(WA_INACTIVE as usize)),
            None,
        );
        assert_eq!(focus::accent(b.owner.0), Accent::Idle);
    });
}

#[test]
fn two_strips_follow_the_clicked_owner_without_hiding_peers() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let a = Fixture::with_visibility(true);
        let b = Fixture::with_visibility(true);
        for f in [&a, &b] {
            let _ = ShowWindow(f.owner.0, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(f.panel.0, SW_SHOWNOACTIVATE);
        }
        SendMessageW(
            b.owner.0,
            WM_ACTIVATE,
            Some(WPARAM(WA_ACTIVE as usize)),
            None,
        );
        let alpha = |panel| {
            assert!(IsWindowVisible(panel).as_bool());
            if GetWindowLongPtrW(panel, GWL_EXSTYLE) & WS_EX_LAYERED.0 as isize == 0 {
                return 255;
            }
            let mut value = 0;
            GetLayeredWindowAttributes(panel, None, Some(&mut value), None).unwrap();
            value
        };
        assert_eq!((alpha(a.panel.0), alpha(b.panel.0)), (255, 255));
        let button = GetDlgItem(Some(a.panel.0), catalog::EFFECT as i32).unwrap();
        SendMessageW(button, WM_MOUSEMOVE, None, None);
        assert_eq!(alpha(a.panel.0), 255);
        assert_eq!(
            focus::accent(b.owner.0),
            crate::desktop::pin_border_style::Accent::Editing
        );
        execute(a.owner.0, &a.state, catalog::EFFECT as usize, false);
        assert_eq!(a.state.canvas.borrow().tool, crate::editor::Tool::Mosaic);
        assert_eq!(b.state.canvas.borrow().tool, crate::editor::Tool::Select);
        assert_eq!((alpha(a.panel.0), alpha(b.panel.0)), (255, 255));
        assert_eq!(
            focus::accent(a.owner.0),
            crate::desktop::pin_border_style::Accent::Editing
        );
        assert_eq!(
            menus::tooltip(&a.state, catalog::OCR as usize, "OCR\tOld"),
            "OCR (Alt+4)"
        );
        assert_eq!(
            menus::tooltip(&a.state, catalog::TRANSLATE as usize, "Translate"),
            "Translate (Alt+5)"
        );
    });
}
