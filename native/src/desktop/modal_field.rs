//! Paint the field's non-client margin without replacing the native EDIT client.
use super::*;
use windows::{
    core::w,
    Win32::UI::{
        Input::KeyboardAndMouse::GetFocus,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
};

const FIELD: windows::core::PCWSTR = w!("Otter.Modal.Field");
const SUBCLASS: usize = 0x4f75;
const TERMINAL: usize = 7;
const DOCUMENT: usize = 9;

#[derive(Clone, Copy)]
pub(in crate::desktop) enum Unit {
    Px = 2,
    Deg = 8,
}

unsafe fn unit(hwnd: HWND) -> Option<&'static str> {
    match GetPropW(hwnd, FIELD).0 as usize {
        2 => Some("px"),
        8 => Some("°"),
        _ => None,
    }
}

pub(in crate::desktop) unsafe fn set_unit(parent: HWND, id: i32, value: Unit) -> Result<()> {
    let edit = GetDlgItem(Some(parent), id)?;
    SetPropW(edit, FIELD, Some(HANDLE(value as usize as _)))?;
    reframe(edit)
}

pub(in crate::desktop) unsafe fn set_terminal(edit: HWND) -> Result<()> {
    SetPropW(edit, FIELD, Some(HANDLE(TERMINAL as _)))?;
    reframe(edit)
}

pub(super) unsafe fn terminal(hwnd: HWND) -> bool {
    GetPropW(hwnd, FIELD).0 as usize == TERMINAL
}

pub(super) unsafe fn installed(hwnd: HWND) -> bool {
    !GetPropW(hwnd, FIELD).is_invalid()
}

pub(super) unsafe fn background(hwnd: HWND) -> u32 {
    if let Some(t) = theme(hwnd) {
        t.colors().field
    } else if terminal(hwnd) {
        0x101510
    } else if GetFocus() == hwnd {
        0x212834
    } else {
        bg_field()
    }
}

/// Multiline, read-only documents keep the native scroll area inside the themed frame.
pub(in crate::desktop) unsafe fn install_document(hwnd: HWND) -> Result<()> {
    install_as(hwnd, DOCUMENT)
}

pub(in crate::desktop) unsafe fn install(hwnd: HWND) -> Result<()> {
    install_as(hwnd, 1)
}

unsafe fn install_as(hwnd: HWND, role: usize) -> Result<()> {
    SetWindowSubclass(hwnd, Some(proc), SUBCLASS, 0).ok()?;
    SetPropW(hwnd, FIELD, Some(HANDLE(role as _)))?;
    let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
    SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_BORDER.0 as isize));
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_CLIENTEDGE.0 as isize));
    reframe(hwnd)
}

unsafe fn reframe(hwnd: HWND) -> Result<()> {
    SetWindowPos(
        hwnd,
        None,
        0,
        0,
        0,
        0,
        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    )
}

unsafe fn margins(hwnd: HWND, height: i32) -> [i32; 4] {
    if GetPropW(hwnd, FIELD).0 as usize == DOCUMENT {
        return [px(hwnd, 8); 4];
    }
    let unit_pad = match unit(hwnd) {
        Some("°") => 24,
        Some(u) if u.len() <= 2 => 34,
        Some(_) => 50,
        None => 8,
    };
    [
        px(hwnd, 8),
        ((height - px(hwnd, 16)) / 2).max(px(hwnd, 2)),
        px(hwnd, unit_pad),
        px(hwnd, 2),
    ]
}

unsafe fn frame(hwnd: HWND, dc: HDC) {
    let mut rc = RECT::default();
    if dc.is_invalid() || GetWindowRect(hwnd, &mut rc).is_err() {
        return;
    }
    rc.right -= rc.left;
    rc.bottom -= rc.top;
    rc.left = 0;
    rc.top = 0;
    let [l, t, r, b] = margins(hwnd, rc.bottom);
    let save = SaveDC(dc);
    if save == 0 {
        return;
    }
    ExcludeClipRect(dc, l, t, rc.right - r, rc.bottom - b);
    let colors = theme(hwnd).map(|t| t.colors());
    let parent_bg = if let Some(c) = colors {
        c.panel
    } else {
        GetParent(hwnd).ok().map_or_else(bg_modal, |parent| {
            let dc_hint = SendMessageW(
                parent,
                WM_MODAL_FIELD_BACKDROP,
                Some(WPARAM(hwnd.0 as usize)),
                None,
            );
            if dc_hint.0 == 0 {
                BG_CARD
            } else {
                (dc_hint.0 - 1) as u32
            }
        })
    };
    aa::fill(dc, rc, parent_bg);
    let focused = GetFocus() == hwnd && IsWindowEnabled(hwnd).as_bool();
    let fill = background(hwnd);
    let focus_color = colors.map_or_else(accent, |c| c.accent);
    let border = if let Some(c) = colors {
        c.edge
    } else if focused {
        accent()
    } else if terminal(hwnd) {
        0x29361e
    } else {
        BORDER_FIELD
    };
    let radius = px(hwnd, 5);
    if focused {
        aa::rounded(dc, rc, radius, fill, focus_color);
        let glow = aa::mix(fill, focus_color, 32, 100);
        aa::outline(dc, aa::inset(rc, 1), (radius - 1).max(1), glow);
    } else {
        aa::rounded(dc, rc, radius, fill, border);
    }
    if let Some(unit) = unit(hwnd) {
        let font = if unit.is_ascii() {
            GetStockObject(ANSI_FIXED_FONT)
        } else {
            let parent = GetParent(hwnd).unwrap_or(hwnd);
            let font = SendMessageW(parent, WM_GETFONT, None, None);
            if font.0 == 0 {
                GetStockObject(DEFAULT_GUI_FONT)
            } else {
                HGDIOBJ(font.0 as _)
            }
        };
        SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, bgr(colors.map_or_else(text_muted, |c| c.muted)));
        let mut unit = unit.encode_utf16().collect::<Vec<_>>();
        rc.left = rc.right - r + px(hwnd, 7);
        rc.right -= px(hwnd, 5);
        DrawTextW(
            dc,
            &mut unit,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
    let _ = RestoreDC(dc, save);
}

unsafe extern "system" fn proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_NCCALCSIZE if lp.0 != 0 => {
            // Both the bare RECT and NCCALCSIZE_PARAMS start with the new bounds.
            let rect = &mut *(lp.0 as *mut RECT);
            let [l, t, r, b] = margins(hwnd, rect.bottom - rect.top);
            rect.left = (rect.left + l).min(rect.right);
            rect.top = (rect.top + t).min(rect.bottom);
            rect.right = (rect.right - r).max(rect.left);
            rect.bottom = (rect.bottom - b).max(rect.top);
            if GetPropW(hwnd, FIELD).0 as usize == DOCUMENT {
                return DefSubclassProc(hwnd, msg, wp, lp);
            }
            LRESULT(0)
        }
        WM_NCPAINT => {
            if GetPropW(hwnd, FIELD).0 as usize == DOCUMENT {
                DefSubclassProc(hwnd, msg, wp, lp);
            }
            let dc = GetWindowDC(Some(hwnd));
            frame(hwnd, dc);
            if !dc.is_invalid() {
                ReleaseDC(Some(hwnd), dc);
            }
            LRESULT(0)
        }
        WM_PRINT if wp.0 != 0 => {
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            if lp.0 & PRF_NONCLIENT as isize != 0 {
                frame(hwnd, HDC(wp.0 as _));
            }
            result
        }
        WM_NCDESTROY => {
            let _ = RemovePropW(hwnd, FIELD);
            let _ = RemoveWindowSubclass(hwnd, Some(proc), id);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => {
            let result = DefSubclassProc(hwnd, msg, wp, lp);
            if matches!(msg, WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE)
                && IsWindow(Some(hwnd)).as_bool()
            {
                let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_FRAME);
            }
            result
        }
    }
}
