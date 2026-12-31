//! Reusable split-button subclass for 28x28 secondary-bar controls: main click cycles immediately, while the 12x12 bottom-right caret (or 450 ms hold) requests a compact popup menu.
use std::cell::Cell;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetDlgCtrlID, GetDlgItem, GetParent, KillTimer, PostMessageW, SendMessageW,
    SetTimer, BM_SETSTATE, WM_CANCELMODE, WM_CAPTURECHANGED, WM_COMMAND, WM_ENABLE, WM_KILLFOCUS,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_TIMER,
};

const SUBCLASS_BASE: usize = 0x4f54_5300;
const HOLD_TIMER: usize = 0x4f54_53ff;
const HOLD_MS: u32 = 450;

thread_local! {
    static MENU_REQUEST: Cell<Option<(isize, u16)>> = const { Cell::new(None) };
    static EXPANDED: Cell<Option<(isize, u16)>> = const { Cell::new(None) };
}

struct SubclassState {
    panel: HWND,
    field_id: u16,
    press_origin: Cell<Option<POINT>>,
    corner_press: Cell<bool>,
    hold_consumed: Cell<bool>,
}

pub(in crate::desktop) struct ExpandedGuard(HWND, u16);
impl ExpandedGuard {
    pub(in crate::desktop) fn enter(panel: HWND, field_id: u16) -> Self {
        EXPANDED.with(|e| e.set(Some((panel.0 as isize, field_id))));
        Self(panel, field_id)
    }
}
impl Drop for ExpandedGuard {
    fn drop(&mut self) {
        EXPANDED.with(|e| {
            if e.get() == Some((self.0 .0 as isize, self.1)) {
                e.set(None);
            }
        });
    }
}

pub(in crate::desktop) fn is_expanded(panel: HWND, field_id: u16) -> bool {
    !panel.is_invalid() && EXPANDED.with(|e| e.get() == Some((panel.0 as isize, field_id)))
}

pub(in crate::desktop) fn hit_corner(width: i32, height: i32, dpi: u32, x: i32, y: i32) -> bool {
    let zone = ((12 * dpi.max(96) as i32) + 48) / 96;
    x >= (width - zone).max(0) && x < width && y >= (height - zone).max(0) && y < height
}

pub(in crate::desktop) fn take_menu_request(panel: HWND, field_id: u16) -> bool {
    MENU_REQUEST.with(|req| {
        if req.get() == Some((panel.0 as isize, field_id)) {
            req.set(None);
            true
        } else {
            false
        }
    })
}

pub(in crate::desktop) unsafe fn sync_buttons(panel: HWND, ids: &[u16]) {
    let Some(root) = neuro_mini_ui::property_window(panel) else {
        return;
    };
    for &field_id in ids {
        let Ok(button) = GetDlgItem(Some(root), i32::from(field_id) * 4) else {
            continue;
        };
        let sub_id = SUBCLASS_BASE + usize::from(field_id);
        let mut existing = 0usize;
        if GetWindowSubclass(button, Some(subclass_proc), sub_id, Some(&mut existing)).as_bool() {
            continue;
        }
        let data = Box::into_raw(Box::new(SubclassState {
            panel,
            field_id,
            press_origin: Cell::new(None),
            corner_press: Cell::new(false),
            hold_consumed: Cell::new(false),
        }));
        if !SetWindowSubclass(button, Some(subclass_proc), sub_id, data as usize).as_bool() {
            drop(Box::from_raw(data));
        }
    }
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    sub_id: usize,
    ptr: usize,
) -> LRESULT {
    let state = &*(ptr as *const SubclassState);
    let point = || POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    match msg {
        WM_LBUTTONDOWN => {
            let pt = point();
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let dpi = GetDpiForWindow(hwnd).max(96);
            let corner = hit_corner(rc.right - rc.left, rc.bottom - rc.top, dpi, pt.x, pt.y);
            state.corner_press.set(corner);
            state.hold_consumed.set(false);
            MENU_REQUEST.with(|req| req.set(None));
            if corner {
                state.press_origin.set(None);
                let _ = KillTimer(Some(hwnd), HOLD_TIMER);
            } else {
                state.press_origin.set(Some(pt));
                if SetTimer(Some(hwnd), HOLD_TIMER, HOLD_MS, None) == 0 {
                    state.press_origin.set(None);
                }
            }
        }
        WM_MOUSEMOVE => {
            if let Some(origin) = state.press_origin.get() {
                let pt = point();
                let tol = ((6 * GetDpiForWindow(hwnd).max(96) as i32) + 48) / 96;
                if (pt.x - origin.x).abs() > tol || (pt.y - origin.y).abs() > tol {
                    state.press_origin.set(None);
                    let _ = KillTimer(Some(hwnd), HOLD_TIMER);
                }
            }
        }
        WM_TIMER if wp.0 == HOLD_TIMER => {
            let _ = KillTimer(Some(hwnd), HOLD_TIMER);
            if state.press_origin.take().is_some()
                && GetCapture() == hwnd
                && IsWindowEnabled(hwnd).as_bool()
            {
                state.hold_consumed.set(true);
                SendMessageW(hwnd, BM_SETSTATE, Some(WPARAM(0)), None);
                let _ = ReleaseCapture();
                MENU_REQUEST.with(|req| req.set(Some((state.panel.0 as isize, state.field_id))));
                if let Ok(parent) = GetParent(hwnd) {
                    let id = GetDlgCtrlID(hwnd) as u16 as usize;
                    let _ = PostMessageW(
                        Some(parent),
                        WM_COMMAND,
                        WPARAM(id),
                        LPARAM(hwnd.0 as isize),
                    );
                }
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            state.press_origin.set(None);
            let _ = KillTimer(Some(hwnd), HOLD_TIMER);
            if state.hold_consumed.replace(false) {
                return LRESULT(0);
            }
            if state.corner_press.replace(false) {
                let pt = point();
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                if pt.x >= 0 && pt.x < rc.right && pt.y >= 0 && pt.y < rc.bottom {
                    MENU_REQUEST
                        .with(|req| req.set(Some((state.panel.0 as isize, state.field_id))));
                }
            }
        }
        WM_CANCELMODE | WM_CAPTURECHANGED | WM_KILLFOCUS | WM_ENABLE | WM_MOUSELEAVE => {
            if msg != WM_MOUSELEAVE {
                state.press_origin.set(None);
                state.corner_press.set(false);
                let _ = KillTimer(Some(hwnd), HOLD_TIMER);
            }
        }
        WM_NCDESTROY => {
            let _ = KillTimer(Some(hwnd), HOLD_TIMER);
            let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), sub_id);
            drop(Box::from_raw(ptr as *mut SubclassState));
            return DefSubclassProc(hwnd, msg, wp, lp);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}
