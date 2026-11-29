//! Private non-input desktop, tiny transparent surfaces, synthetic client
//! messages. Never sample the desktop, register a hotkey or inject OS input.
use super::*;
use crate::desktop::{
    composition_lifetime::Lease,
    workspace_window_fixture::with_private_input_desktop as with_private_desktop,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, SetFocus};
#[path = "whiteboard_selection_tests.rs"]
mod selection;
#[path = "whiteboard_tools_tests.rs"]
mod tools;
fn board() -> Board {
    Board::new(RECT {
        left: 10,
        top: 10,
        right: 106,
        bottom: 74,
    })
}
unsafe fn open(s: &Board) -> HWND {
    let h = CreateDialogIndirectParamW(
        None,
        template().as_ptr().cast(),
        None,
        Some(proc),
        LPARAM(s as *const _ as isize),
    )
    .unwrap();
    assert!(s.error.take().is_none());
    assert!(s.surface.borrow().is_some());
    assert_eq!(GetPropW(h, w!("NonRudeHWND")).0 as usize, 1);
    assert_ne!(
        GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0,
        0
    );
    let _ = ShowWindow(h, SW_SHOW);
    let _ = SetFocus(Some(h));
    assert_eq!(GetFocus(), h);
    h
}
unsafe fn event(h: HWND, msg: u32, w: usize, x: i16, y: i16) {
    SendMessageW(
        h,
        msg,
        Some(WPARAM(w)),
        Some(LPARAM(
            ((u32::from(y as u16) << 16) | u32::from(x as u16)) as isize,
        )),
    );
}
unsafe fn completed(h: HWND, s: &Board, baseline: usize) {
    assert!(s.closed.get());
    assert_eq!(s.period.get(), 0);
    assert!(s.surface.borrow().is_none());
    assert_eq!(s.trail.borrow().points().count(), 0);
    // Modeless fixture: EndDialog marks the modal result; the fixture owns
    // final HWND destruction just as DialogBox owns it in production.
    if IsWindow(Some(h)).as_bool() {
        DestroyWindow(h).unwrap();
    }
    assert!(!IsWindow(Some(h)).as_bool());
    assert_eq!(Lease::used_for_test(), baseline);
}
#[test]
fn private_overlay_draw_clear_fade_escape_and_no_pointer_capture() {
    with_private_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let baseline = Lease::used_for_test();
        let s = board();
        let h = open(&s);
        assert_eq!(s.period.get(), IDLE);
        event(h, WM_MOUSEMOVE, 1, 3, 4); // no accepted press
        assert_eq!(s.trail.borrow().points().count(), 0);
        event(h, WM_LBUTTONDOWN, 1, 3, 4);
        event(h, WM_MOUSEMOVE, 1, 20, 30);
        assert_eq!(s.trail.borrow().points().count(), 2);
        assert_eq!(s.period.get(), 16);
        assert!(GetCapture().is_invalid());
        event(h, WM_TIMER, TIMER, 0, 0); // submit halo + core to a real DComp chain
        assert!(s.error.take().is_none());
        event(h, WM_KEYDOWN, usize::from(b'E'), 0, 0);
        assert_eq!(s.trail.borrow().points().count(), 0);
        event(h, WM_LBUTTONDOWN, 1, 17, 11);
        event(h, WM_LBUTTONUP, 0, 17, 11);
        let later = s.now() + crate::laser_trail::FADE_MS;
        s.event(h, WM_TIMER, WPARAM(TIMER), LPARAM(0), later)
            .unwrap();
        assert_eq!(s.trail.borrow().points().count(), 0);
        assert_eq!(s.period.get(), IDLE);
        event(h, WM_KEYDOWN, 27, 0, 0);
        completed(h, &s, baseline);
    })
}
#[test]
fn private_overlay_cancel_display_change_and_bounded_lifetime_release_the_graph() {
    with_private_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let baseline = Lease::used_for_test();
        for (msg, wp) in [
            (WM_CANCELMODE, 0),
            (WM_DISPLAYCHANGE, 0),
            (WM_DPICHANGED, 0),
            (WM_KILLFOCUS, 0),
            (WM_TIMER, TIMER),
            (WM_CLOSE, 0),
        ] {
            let s = board();
            let h = open(&s);
            if msg != WM_TIMER {
                event(h, WM_LBUTTONDOWN, 1, 9, 11);
                event(h, msg, wp, 0, 0);
            } else {
                let deadline = s.idle_until.get().unwrap();
                s.event(h, msg, WPARAM(wp), LPARAM(0), deadline - 1)
                    .unwrap();
                assert!(!s.closed.get());
                s.event(h, msg, WPARAM(wp), LPARAM(0), deadline).unwrap();
            }
            completed(h, &s, baseline);
        }
        let s = board();
        let h = open(&s);
        event(h, WM_LBUTTONDOWN, 1, 9, 11);
        s.event(h, WM_TIMER, WPARAM(TIMER), LPARAM(0), MAX_MS)
            .unwrap();
        completed(h, &s, baseline);
    })
}

#[test]
fn private_modal_cancel_returns_after_destroying_the_owned_window() {
    thread_local! {static OPENED: Cell<Option<HWND>> = const {Cell::new(None)};}
    unsafe extern "system" fn fixture(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> isize {
        let result = proc(h, m, w, l);
        if m == WM_INITDIALOG {
            OPENED.with(|v| v.set(Some(h)));
            if PostMessageW(Some(h), WM_CANCELMODE, WPARAM(0), LPARAM(0)).is_err() {
                proc(h, WM_CLOSE, WPARAM(0), LPARAM(0));
                OPENED.with(|v| v.set(None));
            }
        }
        result
    }
    with_private_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let baseline = Lease::used_for_test();
        let s = board();
        assert_eq!(
            DialogBoxIndirectParamW(
                None,
                template().as_ptr().cast(),
                None,
                Some(fixture),
                LPARAM(&s as *const _ as isize)
            ),
            1
        );
        let h = OPENED.with(Cell::take).unwrap();
        assert!(!IsWindow(Some(h)).as_bool());
        assert!(s.error.take().is_none());
        completed(h, &s, baseline);
    });
}
