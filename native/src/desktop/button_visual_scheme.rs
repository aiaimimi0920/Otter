//! Observe toolbar lifetime and add host-owned state cues over shared Graphite faces.
#[path = "button_visual_primitives.rs"]
pub(in crate::desktop) mod primitives;
#[path = "button_visual_status_well.rs"]
mod status_well;

pub(in crate::desktop) use primitives::{d2d_color, SIGNAL};
use windows::{
    core::Result,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{
            Controls::DRAWITEMSTRUCT,
            HiDpi::GetDpiForWindow,
            Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
};

const TOOLBAR_SUBCLASS: usize = 0x4f54_4256;

fn px(v: i32, dpi: u32) -> i32 {
    ((i64::from(v) * i64::from(dpi.max(96)) + 48) / 96) as i32
}

pub(in crate::desktop) unsafe fn attach_toolbar(panel: HWND) -> Result<()> {
    let mut old = 0;
    if !GetWindowSubclass(panel, Some(toolbar_proc), TOOLBAR_SUBCLASS, Some(&mut old)).as_bool() {
        SetWindowSubclass(panel, Some(toolbar_proc), TOOLBAR_SUBCLASS, 0).ok()?;
        if let Err(err) = super::strip_theme::attach(panel) {
            let _ = RemoveWindowSubclass(panel, Some(toolbar_proc), TOOLBAR_SUBCLASS);
            return Err(err);
        }
    }
    Ok(())
}

unsafe extern "system" fn toolbar_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_THEMECHANGED | WM_SETTINGCHANGE => super::strip_theme::system_changed(),
        WM_NCDESTROY => {
            super::strip_theme::detach(hwnd);
            let _ = RemoveWindowSubclass(hwnd, Some(toolbar_proc), id);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub(in crate::desktop) unsafe fn paint_property_item(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    item: &DRAWITEMSTRUCT,
    active_tab: u16,
) -> bool {
    if item.CtlID % 4 != 0 {
        return false;
    }
    let field_id = (item.CtlID / 4) as u16;
    if status_well::paint(hwnd, item, field_id) {
        return true;
    }
    use super::pin_settings::{
        BORDER, FLIP_X, FLIP_Y, PIXEL_CRISP, PIXEL_GRID, TAB_LAYERS, TAB_NODE, TAB_SETTINGS,
    };
    // The library owns glyphs, focus, hover and selected faces. The host alone knows
    // which actions latch and which tab is current; retain these non-color cues.
    let mut mark = item.rcItem;
    let dpi = GetDpiForWindow(hwnd);
    let colors = super::strip_theme::current().colors();
    let ink = match field_id {
        TAB_SETTINGS | TAB_LAYERS | TAB_NODE if field_id == active_tab => {
            mark.top = mark.bottom - px(2, dpi);
            mark.left += px(4, dpi);
            mark.right -= px(4, dpi);
            colors.accent
        }
        FLIP_X | FLIP_Y | BORDER | PIXEL_CRISP | PIXEL_GRID | 202 | 203 | 205 | 206 | 212 => {
            mark.left = mark.right - px(6, dpi);
            mark.right -= px(3, dpi);
            mark.top += px(3, dpi);
            mark.bottom = mark.top + px(3, dpi);
            colors.scroll
        }
        _ => return false,
    };
    DefSubclassProc(hwnd, msg, wp, LPARAM(item as *const _ as isize));
    let old = SetDCBrushColor(item.hDC, COLORREF(ink.swap_bytes() >> 8));
    FillRect(item.hDC, &mark, HBRUSH(GetStockObject(DC_BRUSH).0));
    SetDCBrushColor(item.hDC, old);
    true
}
