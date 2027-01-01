//! Compact dialogs share Neuro rendering; preserve system editing, IME, keyboard, and accessibility, taking over appearance only.
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use windows::core::Result;
#[cfg(any(test, feature = "test-support"))]
use windows::Win32::UI::Controls::ODS_HOTLIGHT;
use windows::Win32::UI::Controls::{
    GetComboBoxInfo, COMBOBOXINFO, DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED,
    ODT_COMBOBOX,
};
#[cfg(test)]
use windows::Win32::UI::Controls::{ODS_FLAGS, ODT_BUTTON};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
#[path = "export_dialog_skin.rs"]
pub mod skin;

pub fn color(rgb: u32) -> COLORREF {
    COLORREF(((rgb & 255) << 16) | (rgb & 0xff00) | (rgb >> 16))
}
pub unsafe fn button(hwnd: HWND) -> Result<()> {
    neuro_mini_ui::prepare_button(hwnd)
}
pub unsafe fn background_for(owner: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> Option<isize> {
    if !matches!(
        message,
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX
    ) {
        return None;
    }
    let p = skin::palette(owner);
    let dc = HDC(wp.0 as *mut _);
    let mut class = [0u16; 16];
    let len = GetClassNameW(HWND(lp.0 as *mut _), &mut class) as usize;
    let editing = message == WM_CTLCOLOREDIT
        || (len == 4 && String::from_utf16_lossy(&class[..len]).eq_ignore_ascii_case("Edit"));
    let bg = color(if editing || message == WM_CTLCOLORLISTBOX {
        p.control
    } else {
        p.surface
    });
    let child = HWND(lp.0 as *mut _);
    let muted = !child.is_invalid() && !IsWindowEnabled(child).as_bool();
    let _ = SetTextColor(dc, color(if muted { p.muted } else { p.text }));
    let _ = SetBkColor(dc, bg);
    SetDCBrushColor(dc, bg);
    Some(GetStockObject(DC_BRUSH).0 as isize)
}
pub unsafe fn draw_action_button(item: &DRAWITEMSTRUCT) {
    let w = (item.rcItem.right - item.rcItem.left).max(1);
    let h = (item.rcItem.bottom - item.rcItem.top).max(1);
    let mem_dc = CreateCompatibleDC(Some(item.hDC));
    let mem_bmp = if !mem_dc.is_invalid() {
        CreateCompatibleBitmap(item.hDC, w, h)
    } else {
        HBITMAP::default()
    };
    let buffered = !mem_dc.is_invalid() && !mem_bmp.is_invalid();
    let (dc, rc, old_bmp) = if buffered {
        let old = SelectObject(mem_dc, HGDIOBJ(mem_bmp.0));
        (
            mem_dc,
            RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            },
            Some(old),
        )
    } else {
        (item.hDC, item.rcItem, None)
    };
    let p = skin::palette(item.hwndItem);
    let mut cursor = POINT::default();
    let mut screen = RECT::default();
    let hot = GetCursorPos(&mut cursor).is_ok()
        && GetWindowRect(item.hwndItem, &mut screen).is_ok()
        && cursor.x >= screen.left
        && cursor.x < screen.right
        && cursor.y >= screen.top
        && cursor.y < screen.bottom;
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    let focus = item.itemState.0 & ODS_FOCUS.0 != 0;
    SetDCBrushColor(
        dc,
        color(if hot || focus || item.itemState.0 & ODS_SELECTED.0 != 0 {
            p.control
        } else {
            p.surface
        }),
    );
    FillRect(dc, &rc, HBRUSH(GetStockObject(DC_BRUSH).0));
    let ink = color(if disabled { p.muted } else { p.text });
    let _ = SetTextColor(dc, ink);
    let _ = SetBkMode(dc, TRANSPARENT);
    let font_msg = SendMessageW(item.hwndItem, WM_GETFONT, None, None);
    let font = if font_msg.0 != 0 {
        HGDIOBJ(font_msg.0 as *mut _)
    } else {
        GetStockObject(DEFAULT_GUI_FONT)
    };
    let old_font = SelectObject(dc, font);
    let mut text = [0u16; 128];
    let len = GetWindowTextW(item.hwndItem, &mut text) as usize;
    let mut bounds = rc;
    DrawTextW(
        dc,
        &mut text[..len],
        &mut bounds,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    let _ = SelectObject(dc, old_font);
    if let Some(old) = old_bmp {
        let _ = BitBlt(
            item.hDC,
            item.rcItem.left,
            item.rcItem.top,
            w,
            h,
            Some(mem_dc),
            0,
            0,
            SRCCOPY,
        );
        let _ = SelectObject(mem_dc, old);
        let _ = DeleteObject(HGDIOBJ(mem_bmp.0));
    }
    if !mem_dc.is_invalid() {
        let _ = DeleteDC(mem_dc);
    }
}
