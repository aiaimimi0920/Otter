//! Real modal window on a non-input desktop. Drive only its local procedure;
//! no system input injection, clipboard, desktop screenshot or display change.
use super::*;
use crate::desktop::workspace_window_fixture::with_private_input_desktop;
const STEP: u32 = WM_APP + 12;
const BASE: Target = Target {
    display: 17,
    generation: 31,
    dpi: 144,
    bounds: RECT {
        left: -240,
        top: 32,
        right: -80,
        bottom: 152,
    },
};
thread_local! {
    static CURRENT:Cell<Target>=const{Cell::new(BASE)};
    static CLOCK:Cell<u64>=const{Cell::new(100)};
    static CASE:Cell<u32>=const{Cell::new(0)};
    static OPEN:Cell<HWND>=const{Cell::new(HWND(std::ptr::null_mut()))};
    static BEFORE:Cell<bool>=const{Cell::new(false)};
    static DRAG:Cell<(u16,u16,u16,u16)>=const{Cell::new((159,119,39,19))};
}
fn point(x: u16, y: u16) -> LPARAM {
    LPARAM(((u32::from(y) << 16) | u32::from(x)) as isize)
}
unsafe extern "system" fn drive(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> isize {
    if m == WM_INITDIALOG {
        let v = dialog(h, m, w, l);
        OPEN.set(h);
        if PostMessageW(Some(h), STEP, WPARAM(0), LPARAM(0)).is_err() {
            dialog(h, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        return v;
    }
    if m != STEP {
        return dialog(h, m, w, l);
    }
    let _ = SetFocus(Some(h));
    dialog(h, WM_KEYDOWN, WPARAM(13), LPARAM(0)); // no selection
    let (x, y, a, b) = DRAG.get();
    dialog(h, WM_LBUTTONDOWN, WPARAM(1), point(x, y));
    dialog(h, WM_LBUTTONUP, WPARAM(0), point(a, b));
    dialog(h, WM_KEYDOWN, WPARAM(13), LPARAM(0)); // outline not painted yet
    let _ = UpdateWindow(h);
    dialog(h, WM_KEYDOWN, WPARAM(13), LPARAM(1 << 30)); // repeat isn't confirmation
    let Some(s) = (GetWindowLongPtrW(h, USER) as *const Selector<'_>).as_ref() else {
        return 1;
    };
    BEFORE.set(!s.ended.get() && s.painted.get());
    if !BEFORE.get() {
        eprintln!(
            "geometry fixture: focus={} visible={} released={} painted={} ended={} outline={:?}",
            GetFocus() == h,
            IsWindowVisible(h).as_bool(),
            s.released.get(),
            s.painted.get(),
            s.ended.get(),
            s.outline.get()
        );
    }
    let case = CASE.get();
    let mut t = CURRENT.get();
    match case {
        1 => {
            dialog(h, WM_CANCELMODE, WPARAM(0), LPARAM(0));
        }
        2 => {
            dialog(h, WM_KILLFOCUS, WPARAM(0), LPARAM(0));
        }
        3 => t.generation += 1,
        4 => t.display += 1,
        5 => t.bounds.left += 1,
        6 => t.dpi += 24,
        7 => CLOCK.set(15100),
        8 => {
            dialog(h, WM_KEYDOWN, WPARAM(27), LPARAM(0));
        }
        9 => {
            dialog(h, WM_LBUTTONDOWN, WPARAM(1), point(160, 120));
        }
        _ => {}
    }
    CURRENT.set(t);
    // A pending timer detects staleness even without further input.
    if (3..=7).contains(&case) {
        dialog(h, WM_TIMER, WPARAM(TIMER), LPARAM(0));
    }
    dialog(h, WM_KEYDOWN, WPARAM(13), LPARAM(0));
    // Fail closed instead of hanging the harness if the positive path broke.
    dialog(h, WM_CANCELMODE, WPARAM(0), LPARAM(0));
    1
}
unsafe fn owner() -> crate::desktop::Window {
    crate::desktop::Window(
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("private owner"),
            WS_POPUP,
            0,
            0,
            40,
            30,
            None,
            None,
            None,
            None,
        )
        .unwrap(),
    )
}
unsafe fn run(h: HWND, case: u32) -> Option<Receipt> {
    CURRENT.set(BASE);
    CLOCK.set(100);
    CASE.set(case);
    BEFORE.set(false);
    let result = select(
        h,
        BASE,
        &|| Some(CURRENT.get()),
        &|| CLOCK.get(),
        Some(drive),
    );
    assert!(
        BEFORE.get(),
        "case {case}: release and key repeat must still be pending after painting"
    );
    assert!(
        !IsWindow(Some(OPEN.get())).as_bool(),
        "case {case}: selector leaked"
    );
    result
}
pub(in crate::desktop::whiteboard_overlay) unsafe fn confirmed_tile(
    target: Target,
    requested: RECT,
    current: &dyn Fn() -> Option<Target>,
    case: u32,
) -> Option<Receipt> {
    let h = owner();
    CURRENT.set(target);
    CLOCK.set(100);
    CASE.set(case);
    DRAG.set((
        (requested.right - 1 - target.bounds.left).try_into().ok()?,
        (requested.bottom - 1 - target.bounds.top).try_into().ok()?,
        (requested.left - target.bounds.left).try_into().ok()?,
        (requested.top - target.bounds.top).try_into().ok()?,
    ));
    let receipt = select(
        h.0,
        target,
        &|| current().filter(|t| *t == CURRENT.get()),
        &|| CLOCK.get(),
        Some(drive),
    );
    assert!(!IsWindow(Some(OPEN.get())).as_bool());
    receipt
}
#[test]
fn geometry_dialog_returns_only_a_fresh_single_use_confirmed_physical_region() {
    with_private_input_desktop(|| unsafe {
        let h = owner();
        let expected = RECT {
            left: -201,
            top: 51,
            right: -80,
            bottom: 152,
        };
        assert_eq!(
            run(h.0, 0).unwrap().consume(Some(BASE), 2099),
            Some(expected)
        );
        assert!(run(h.0, 0).unwrap().consume(Some(BASE), 2100).is_none());
        assert!(run(h.0, 0).unwrap().consume(None, 101).is_none());
        assert!(run(h.0, 0)
            .unwrap()
            .consume(
                Some(Target {
                    generation: 32,
                    ..BASE
                }),
                101
            )
            .is_none());
    });
}
#[test]
fn geometry_dialog_drops_cancel_focus_target_and_timeout_without_handoff() {
    with_private_input_desktop(|| unsafe {
        let h = owner();
        for case in 1..=9 {
            assert!(run(h.0, case).is_none(), "case {case} leaked a receipt");
        }
    });
}
