//! The shared toolbar fixes its item list at creation. Keep its slot layout, hit areas and
//! theme refresh intact; paint the conditional group boundary only on the pin's slot face.
use super::catalog;
use crate::desktop::{chrome_skin, edit_extension_toolbar};
use windows::core::Result;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{FillRect, GetStockObject, SetDCBrushColor, DC_BRUSH, HBRUSH};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODT_BUTTON};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, GetWindowLongW, GetWindowRect, GWL_STYLE, WM_DRAWITEM, WM_NCDESTROY, WS_VISIBLE,
};

pub(super) unsafe fn attach(panel: HWND) -> Result<()> {
    SetWindowSubclass(panel, Some(paint), 1, 0).ok()
}

unsafe extern "system" fn paint(
    panel: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(panel, Some(paint), id);
    }
    let result = DefSubclassProc(panel, msg, wp, lp);
    if msg == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        if item.CtlType == ODT_BUTTON && edit_extension_toolbar::handles(item.CtlID as usize) {
            draw(panel, item);
        }
    }
    result
}

unsafe fn draw(panel: HWND, item: &DRAWITEMSTRUCT) {
    let Ok(crop) = GetDlgItem(Some(panel), i32::from(catalog::CROP)) else {
        return;
    };
    // The panel itself can still be hidden during buffered preparation. Disabled slots
    // remain visible, but a wrapped slot must not start a row with an orphaned line.
    let visible = |hwnd| GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0;
    let mut left = RECT::default();
    let mut right = RECT::default();
    if !visible(crop)
        || !visible(item.hwndItem)
        || GetWindowRect(crop, &mut left).is_err()
        || GetWindowRect(item.hwndItem, &mut right).is_err()
        || left.top != right.top
        || left.right != right.left
    {
        return;
    }
    // Match the 12 DIP rule on a 28 DIP face, inside the 2 DIP leading margin.
    let r = item.rcItem;
    let px = |dip: i32| ((r.bottom - r.top) * dip + 14) / 28;
    let line = RECT {
        left: r.left,
        right: r.left + px(1).max(1),
        top: r.top + px(8),
        bottom: r.bottom - px(8),
    };
    let line_color = match crate::desktop::strip_theme::current() {
        neuro_mini_ui::theme::Graphite::Dark => 0x2d333d,
        neuro_mini_ui::theme::Graphite::Light => 0xdce1e4,
    };
    let old = SetDCBrushColor(item.hDC, COLORREF(chrome_skin::bgr(line_color)));
    FillRect(item.hDC, &line, HBRUSH(GetStockObject(DC_BRUSH).0));
    SetDCBrushColor(item.hDC, old);
}
