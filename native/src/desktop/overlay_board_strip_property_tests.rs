//! Real secondary-toolbar message admission on a private Win32 desktop.
use super::*;
use crate::desktop::{
    edit_properties::REVIEW_MARK, workspace_window_fixture::with_private_input_desktop, Apartment,
    Window,
};

#[test]
fn overlay_strip_rejects_old_property_context_without_losing_current_edits() {
    with_private_input_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let owner = Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("overlay property fixture"),
                WS_POPUP,
                40,
                40,
                320,
                240,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let board = RefCell::new(OverlayBoard::new());
        board.borrow_mut().execute_command(0x4E);
        assert_eq!(board.borrow().canvas.tool, Tool::Serial);
        let strip =
            OverlayStrip::spawn(owner.0, StripPlacement::AttachedPin, false, &board.borrow())
                .unwrap();
        let click = || {
            let root = neuro_mini_ui::property_window(strip.panel).unwrap();
            let child = GetDlgItem(Some(root), i32::from(REVIEW_MARK) * 4).unwrap();
            SendMessageW(child, BM_CLICK, None, None);
            let mut msg = MSG::default();
            while PeekMessageW(
                &mut msg,
                Some(owner.0),
                STRIP_EXEC_MSG,
                STRIP_EXEC_MSG,
                PM_REMOVE,
            )
            .as_bool()
            {
                if msg.wParam.0 == usize::from(REVIEW_MARK) {
                    assert_eq!(msg.lParam.0, neuro_mini_ui::PROPERTY);
                    return msg;
                }
            }
            panic!("real property button did not post an edit");
        };
        let mark = || board.borrow().canvas.tool_profiles.review_mark;
        let initial = mark();
        let old = click();
        strip.prop_context.set(strip.prop_context.get() + 1);
        assert_eq!(
            strip.dispatch_exec(&board, old.wParam, old.lParam, || true),
            BoardOutcome::Idle
        );
        assert_eq!(mark(), initial);

        let new = click();
        assert_eq!(
            strip.dispatch_exec(&board, new.wParam, new.lParam, || true),
            BoardOutcome::Repaint
        );
        assert_eq!(mark(), crate::editor::stamp::Mark::next(initial));
    });
}
