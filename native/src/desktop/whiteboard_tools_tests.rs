//! Exercise the actual window procedure and DComp renderer without moving a cursor.
use super::*;
use crate::editor::Tool;
use toolbar::Action;

#[test]
fn toolbar_and_focused_gestures_use_editor_geometry_without_capture() {
    with_private_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let baseline = Lease::used_for_test();
        let s = Board::new(RECT {
            left: 0,
            top: 0,
            right: 700,
            bottom: 160,
        });
        let h = open(&s);
        for (i, (a, tool, key)) in [
            (Action::Pen, Tool::Paintbrush, b'B'),
            (Action::Arrow, Tool::Arrow, b'L'),
            (Action::Rect, Tool::Rectangle, b'R'),
            (Action::Spot, Tool::SpotEllipse, b'O'),
        ]
        .into_iter()
        .enumerate()
        {
            event(h, WM_LBUTTONDOWN, 1, ((i + 1) * 100 + 50) as i16, 145);
            event(h, WM_LBUTTONUP, 0, ((i + 1) * 100 + 50) as i16, 145);
            assert_eq!(s.ink.borrow().action, a);
            event(h, WM_LBUTTONDOWN, 1, 35, 12);
            event(h, WM_MOUSEMOVE, 1, 17, 27);
            event(h, WM_TIMER, TIMER, 0, 0);
            assert!(s.error.take().is_none());
            event(h, WM_LBUTTONUP, 0, 9, 31);
            event(h, WM_TIMER, TIMER, 0, 0);
            let ink = s.ink.borrow();
            assert_eq!(ink.editor.elements().len(), i + 1);
            let stroke = &ink.editor.elements()[i];
            assert_eq!(stroke.tool, tool);
            assert_eq!(stroke.points[0], crate::viewport::Point { x: 35., y: 12. });
            assert_eq!(stroke.points.last().unwrap().x, 9.);
            assert_eq!(stroke.points.len(), if i == 0 { 3 } else { 2 });
            if tool == Tool::Arrow {
                assert!(stroke.has_straight_arrow());
            }
            assert_eq!(s.period.get(), IDLE);
            assert!(GetCapture().is_invalid());
            drop(ink);
            event(h, WM_KEYDOWN, b'1' as usize, 0, 0);
            event(h, WM_KEYDOWN, key as usize, 0, 0);
            assert_eq!(s.ink.borrow().action, a);
        }
        event(h, WM_LBUTTONDOWN, 1, 550, 145);
        assert!(!s.ink.borrow().editor.has_edit_state());
        event(h, WM_LBUTTONDOWN, 1, 650, 145);
        completed(h, &s, baseline);
    })
}

#[test]
fn private_shift_pass_rejects_gestures_and_restores_or_exits_on_deadline() {
    with_private_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let baseline = Lease::used_for_test();
        let back = crate::desktop::Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("BUTTON"),
                w!("fixture"),
                WS_POPUP | WS_VISIBLE,
                10,
                10,
                96,
                64,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let s = board();
        let h = open(&s);
        let p = POINT { x: 30, y: 30 };
        let original = GetWindowLongW(h, GWL_EXSTYLE);
        assert_eq!(WindowFromPoint(p), h);
        event(h, WM_KEYDOWN, 0x10, 0, 0);
        assert_eq!(WindowFromPoint(p), back.0);
        event(h, WM_LBUTTONDOWN, 1, 9, 7);
        event(h, WM_KEYDOWN, b'B' as usize, 0, 0);
        assert_eq!(s.ink.borrow().action, Action::Laser);
        assert_eq!(s.trail.borrow().points().count(), 0);
        assert!(GetCapture().is_invalid());
        event(h, WM_KEYUP, 0x10, 0, 0);
        assert_eq!(GetWindowLongW(h, GWL_EXSTYLE), original);
        assert_eq!(WindowFromPoint(p), h);
        event(h, WM_LBUTTONDOWN, 1, 9, 7);
        assert_eq!(s.trail.borrow().points().count(), 1);
        event(h, WM_KEYDOWN, 0x10, 0, 0);
        let deadline = s.pass.get().unwrap().1;
        s.event(h, WM_TIMER, WPARAM(TIMER), LPARAM(0), deadline)
            .unwrap();
        completed(h, &s, baseline);
        assert_eq!(WindowFromPoint(p), back.0);
    })
}

#[test]
fn transient_editor_caps_marks_and_samples_until_explicit_clear() {
    let mut ink = ink::Ink::default();
    ink.select(Action::Pen);
    let p = |x| crate::viewport::Point { x, y: 5. };
    ink.input(WM_LBUTTONDOWN, p(0.)).unwrap();
    for x in 1..300 {
        ink.input(WM_MOUSEMOVE, p(x as f32)).unwrap();
    }
    ink.input(WM_LBUTTONUP, p(300.)).unwrap();
    assert_eq!(ink.editor.elements()[0].points.len(), 256);
    for _ in 1..48 {
        ink.input(WM_LBUTTONDOWN, p(10.)).unwrap();
        ink.input(WM_LBUTTONUP, p(12.)).unwrap();
    }
    assert!(!ink.input(WM_LBUTTONDOWN, p(1.)).unwrap());
    assert_eq!(ink.editor.elements().len(), 48);
    ink.select(Action::Clear);
    assert!(ink.input(WM_LBUTTONDOWN, p(1.)).unwrap());
    ink.select(Action::Laser);
    assert!(!ink.editor.has_edit_state());
}
