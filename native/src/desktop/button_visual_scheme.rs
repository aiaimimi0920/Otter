//! Keep the shared strip's native hover and focus handling, with one Graphite selection face.
#[path = "button_visual_pin_selection.rs"]
pub(in crate::desktop) mod selection;
pub(in crate::desktop) use selection::active_face;
#[path = "button_visual_primitives.rs"]
pub(in crate::desktop) mod primitives;
#[path = "button_visual_status_well.rs"]
mod status_well;

pub(in crate::desktop) use primitives::{d2d_color, SIGNAL};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{WM_NCDESTROY, WM_SETTINGCHANGE, WM_THEMECHANGED};

const TOOLBAR_SUBCLASS: usize = 0x4f54_4256;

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
    item: &DRAWITEMSTRUCT,
    active_tab: u16,
) -> bool {
    if item.CtlID % 4 != 0 {
        return false;
    }
    let field_id = (item.CtlID / 4) as u16;
    status_well::paint(hwnd, item, field_id) || selection::paint(hwnd, item, field_id, active_tab)
}
