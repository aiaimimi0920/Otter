//! Check the two independent HWNDs, not just the symbolic focus model.
use super::*;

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
            let mut value = 0;
            GetLayeredWindowAttributes(panel, None, Some(&mut value), None).unwrap();
            value
        };
        assert_eq!((alpha(a.panel.0), alpha(b.panel.0)), (115, 255));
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
        assert_eq!((alpha(a.panel.0), alpha(b.panel.0)), (255, 115));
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
