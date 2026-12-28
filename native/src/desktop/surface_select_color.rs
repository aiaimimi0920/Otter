//! HWND-owned declared colors; painting only composites colors, without CSS parsing or business state.
use super::*;
use crate::desktop::surface_control_color::{self as owner, Palette};
use crate::desktop::{modal_shell::bgr, strip_theme, surface_control_colors};
pub(super) unsafe fn clear(hwnd: HWND) {
    owner::clear(hwnd);
}
pub(super) fn update(hwnd: HWND, value: Palette) -> Result<()> {
    if !owner::update(hwnd, value)? {
        return Ok(());
    }
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
        redraw_list(hwnd, false);
        Ok(())
    }
}
pub(super) unsafe fn redraw_list(hwnd: HWND, refresh_scrollbar: bool) {
    use windows::Win32::UI::Controls::{GetComboBoxInfo, COMBOBOXINFO};
    let mut info = COMBOBOXINFO {
        cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32,
        ..Default::default()
    };
    if GetComboBoxInfo(hwnd, &mut info).is_ok() && !info.hwndList.is_invalid() {
        let _ = InvalidateRect(Some(info.hwndList), None, true);
        if refresh_scrollbar {
            surface_control_colors::scrollbar(info.hwndList);
        }
    }
}
pub(super) unsafe fn normal(
    hwnd: HWND,
    background: COLORREF,
    ink: COLORREF,
    enabled: bool,
) -> (COLORREF, COLORREF) {
    let mut palette = owner::current(hwnd);
    if !enabled {
        palette.foreground = None;
    }
    palette.resolve(background, ink)
}
pub(super) unsafe fn list(hwnd: HWND) -> (COLORREF, COLORREF) {
    let c = strip_theme::current().colors();
    normal(hwnd, bgr(c.control), bgr(c.text), true)
}
