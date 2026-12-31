//! Atomic offscreen `WM_PRINT` modal presentation, `SWP_NOREDRAW` child visibility updates,
//! and `#32770` `BS_OWNERDRAW` button style locking to prevent Windows 11 UxTheme scale jitter.
use crate::win_prelude::windowsandmessaging::*;
use std::cell::Cell;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
    GetWindowDC, InvalidateRect, RedrawWindow, ReleaseDC, SelectObject, UpdateWindow, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ, RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE,
    RDW_VALIDATE, SRCCOPY,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

const BTN_LOCK_SUBCLASS: usize = 0x4F54_424C;
const BM_SETSTYLE_MSG: u32 = 0x00F4;
const BM_GETSTATE_MSG: u32 = 0x00F2;

thread_local! {
    static IN_ATOMIC_PRESENT: Cell<bool> = const { Cell::new(false) };
}

unsafe fn button_visual_bits(hwnd: HWND) -> u8 {
    let hover = !GetPropW(hwnd, w!("NeuroMini.Button.Hover")).is_invalid();
    let pushed = (SendMessageW(hwnd, BM_GETSTATE_MSG, None, None).0 & 0x0004) != 0;
    let focused = GetFocus() == hwnd;
    (hover as u8) | ((pushed as u8) << 1) | ((focused as u8) << 2)
}

/// Prevent `#32770` `DefDlgProc` / `xxxCheckDefPushButton` from sending `BM_SETSTYLE` to strip
/// `BS_OWNERDRAW` (which otherwise triggers Windows 11 UxTheme push-button inward scale jitter).
pub(super) unsafe fn lock_ownerdraw_button(ctl: HWND) {
    let _ = SetWindowSubclass(ctl, Some(lock_button_proc), BTN_LOCK_SUBCLASS, 0);
}

unsafe extern "system" fn lock_button_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_GETDLGCODE => {
            let def_id = GetParent(hwnd)
                .ok()
                .map(|p| (SendMessageW(p, DM_GETDEFID, None, None).0 & 0xffff) as i32)
                .filter(|&id| id != 0)
                .unwrap_or(IDOK.0);
            let code = if GetFocus() == hwnd || GetDlgCtrlID(hwnd) == def_id {
                DLGC_BUTTON | DLGC_DEFPUSHBUTTON
            } else {
                DLGC_BUTTON
            };
            return LRESULT(code as isize);
        }
        BM_SETSTYLE_MSG => {
            let cur = GetWindowLongPtrW(hwnd, GWL_STYLE);
            if (cur & 0x0F) != BS_OWNERDRAW as isize {
                SetWindowLongPtrW(hwnd, GWL_STYLE, (cur & !0x0F) | BS_OWNERDRAW as isize);
            }
            if lp.0 != 0 {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(lock_button_proc), id);
        }
        _ => {}
    }
    let track_transition = matches!(
        msg,
        WM_MOUSEMOVE | 0x02A3 | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_SETFOCUS | WM_KILLFOCUS
    );
    let before = if track_transition {
        button_visual_bits(hwnd)
    } else {
        0
    };
    let out = DefSubclassProc(hwnd, msg, wp, lp);
    if track_transition && IsWindowVisible(hwnd).as_bool() && button_visual_bits(hwnd) != before {
        if !GetPropW(hwnd, w!("Otter.Modal.Segment")).is_invalid() {
            if let Ok(parent) = GetParent(hwnd) {
                present_atomic(parent);
                return out;
            }
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        let _ = UpdateWindow(hwnd);
    }
    out
}

/// Toggle child control visibility without synchronous screen erase/paint (`SWP_NOREDRAW`).
pub(in crate::desktop) unsafe fn set_child_visible_quiet(ctl: HWND, visible: bool) {
    if ctl.is_invalid() {
        return;
    }
    let has_visible_bit = (GetWindowLongPtrW(ctl, GWL_STYLE) & WS_VISIBLE.0 as isize) != 0;
    if has_visible_bit == visible {
        return;
    }
    let flag = if visible {
        SWP_SHOWWINDOW
    } else {
        SWP_HIDEWINDOW
    };
    let _ = SetWindowPos(
        ctl,
        None,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | flag,
    );
}

/// Composite the entire modal surface + all visible child controls into one offscreen DIB and
/// present to the window DC in a single `BitBlt` so tab switches and sibling selection updates never tear.
pub(in crate::desktop) unsafe fn present_atomic(hwnd: HWND) {
    if hwnd.is_invalid() || !IsWindow(Some(hwnd)).as_bool() {
        return;
    }
    if !IsWindowVisible(hwnd).as_bool() {
        let _ = RedrawWindow(
            Some(hwnd),
            None,
            None,
            RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
        );
        return;
    }
    if IN_ATOMIC_PRESENT.replace(true) {
        return;
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            IN_ATOMIC_PRESENT.set(false);
        }
    }
    let _reset = Reset;

    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err()
        || !(1..=4096).contains(&rc.right)
        || !(1..=4096).contains(&rc.bottom)
    {
        return;
    }
    let focus = GetFocus();
    let hide_caret = !focus.is_invalid() && IsChild(hwnd, focus).as_bool();
    if hide_caret {
        let _ = HideCaret(Some(focus));
    }
    let mem = CreateCompatibleDC(None);
    if !mem.is_invalid() {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: rc.right,
                biHeight: -rc.bottom,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        if let Ok(bmp) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(mem, HGDIOBJ(bmp.0));
            SendMessageW(
                hwnd,
                WM_PRINT,
                Some(WPARAM(mem.0 as usize)),
                Some(LPARAM(
                    (PRF_ERASEBKGND | PRF_CLIENT | PRF_CHILDREN) as isize,
                )),
            );
            let win_dc = GetWindowDC(Some(hwnd));
            if !win_dc.is_invalid() {
                let mut wrc = RECT::default();
                let mut origin = POINT::default();
                let _ = GetWindowRect(hwnd, &mut wrc);
                let _ = ClientToScreen(hwnd, &mut origin);
                let _ = BitBlt(
                    win_dc,
                    origin.x - wrc.left,
                    origin.y - wrc.top,
                    rc.right,
                    rc.bottom,
                    Some(mem),
                    0,
                    0,
                    SRCCOPY,
                );
                ReleaseDC(Some(hwnd), win_dc);
                let _ = RedrawWindow(Some(hwnd), None, None, RDW_VALIDATE | RDW_ALLCHILDREN);
            }
            let _ = SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
        }
        let _ = DeleteDC(mem);
    }
    if hide_caret {
        let _ = ShowCaret(Some(focus));
    }
}
