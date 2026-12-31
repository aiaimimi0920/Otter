//! Theme only the host's native widgets. Scene rendering, geometry and input are not replayed.
use super::{modal_shell::bgr, strip_theme};
use neuro_mini_ui::theme::Graphite;
use windows::core::w;
#[cfg(test)]
use windows::Win32::Foundation::RECT;
use windows::Win32::Foundation::{COLORREF, HWND, LRESULT};
use windows::Win32::Graphics::Gdi::{
    GetStockObject, SetBkColor, SetDCBrushColor, SetTextColor, DC_BRUSH, HDC,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};
// Classic parameter-panel COMBOBOX fallback; live Surface controls always pass Graphite.
pub(super) const TEXT: COLORREF = COLORREF(0xeff8f7);
pub(super) const BACKGROUND: COLORREF = COLORREF(0x201711);
pub(super) const HOVER: COLORREF = COLORREF(0x2c2218);
pub(super) const MUTED: COLORREF = COLORREF(0x9f9a92);
pub(super) const FOCUS: COLORREF = COLORREF(0x38ffd9);
pub(super) const LINE: COLORREF = COLORREF(0x3b332e);
pub(super) unsafe fn enabled() -> bool {
    let mut contrast = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // If reading fails or high contrast is requested, retain system painting rather than override accessibility colors.
    if SystemParametersInfoW(
        SPI_GETHIGHCONTRAST,
        contrast.cbSize,
        Some((&mut contrast as *mut HIGHCONTRASTW).cast()),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    )
    .is_err()
        || contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
    {
        return false;
    }
    true
}
pub(super) unsafe fn paint(dc: HDC) -> Option<LRESULT> {
    if dc.is_invalid() || !enabled() {
        return None;
    }
    let c = strip_theme::current().colors();
    Some(brush(dc, bgr(c.field), bgr(c.text)))
}
pub(super) unsafe fn brush(dc: HDC, bg: COLORREF, ink: COLORREF) -> LRESULT {
    SetTextColor(dc, ink);
    SetBkColor(dc, bg);
    SetDCBrushColor(dc, bg);
    LRESULT(GetStockObject(DC_BRUSH).0 as isize)
}

pub(super) unsafe fn scrollbar(hwnd: HWND) {
    use windows::Win32::UI::Controls::SetWindowTheme;
    let scheme = match (enabled(), strip_theme::current()) {
        (false, _) => windows::core::PCWSTR::null(),
        (true, Graphite::Light) => w!("Explorer"),
        (true, Graphite::Dark) => w!("DarkMode_Explorer"),
    };
    // System scrollbars are optional chrome; preserve native scrolling if the scheme is unavailable.
    let _ = SetWindowTheme(hwnd, scheme, None);
}

pub(super) unsafe fn refresh(root: HWND) {
    // No Host borrow or field re-sync here: either would risk interrupting a draft/drag.
    // RedrawWindow handles all children; a COMBOBOX popup is a separate top-level HWND.
    for (class, edit) in [(w!("EDIT"), true), (w!("COMBOBOX"), false)] {
        let mut previous = None;
        for _ in 0..64 {
            if !strip_theme::modeless::tracks(root) {
                return;
            }
            let Ok(child) = FindWindowExW(Some(root), previous, class, None) else {
                break;
            };
            previous = Some(child);
            if edit {
                super::surface_edit_control::refresh_scrollbar(child);
            } else {
                super::surface_select_control::refresh_list(child);
            }
        }
    }
}

#[cfg(test)]
pub(super) unsafe fn save_sample(hwnd: HWND, name: &str, pixels: &[[u8; 3]]) {
    use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
    if std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR").is_none() {
        return;
    }
    let mut bounds = RECT::default();
    GetClientRect(hwnd, &mut bounds).unwrap();
    assert_eq!(pixels.len(), (bounds.right * bounds.bottom) as usize);
    let size = D2D_SIZE_U {
        width: bounds.right as u32,
        height: bounds.bottom as u32,
    };
    let suffix = match strip_theme::current() {
        Graphite::Dark => "dark",
        Graphite::Light => "light",
    };
    let bgra: Vec<_> = pixels.iter().map(|&[b, g, r]| [b, g, r, 255]).collect();
    strip_theme::samples::save_pixels(&format!("surface-{name}-{suffix}"), size, &bgra);
}
