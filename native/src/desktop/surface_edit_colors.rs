//! EDIT declared-color and destruction wiring; independent of temporarily removed reentrant Hosts, with no business-state pointers.
use super::*;
use crate::desktop::{
    modal_shell::bgr, strip_theme, surface_control_color as owner, surface_control_colors as theme,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
const ID: usize = 0x4f544543;
impl Control {
    pub fn set_colors(&self, colors: [crate::surface_color::Color; 2]) -> Result<()> {
        self.set_palette(owner::Palette {
            foreground: Some(colors[0]),
            background: Some(colors[1]),
        })
    }
    // The modal field reserves its own padding. Never put this over textarea box geometry,
    // tight controls, large scene typography or a scene-provided fill. No reframe at refresh.
    pub(in crate::desktop) fn frame_if_room(
        &self,
        size: [f32; 2],
        font: Option<&crate::surface_presentation::ControlFont>,
        palette: owner::Palette,
    ) -> Result<()> {
        if !self.multiline
            && size[0] >= 64.
            && size[1] >= 26.
            && font.is_none_or(|f| f.size <= 16.)
            && palette == owner::Palette::default()
        {
            unsafe {
                if theme::enabled() {
                    crate::desktop::modal_shell::field::install(self.hwnd()?)?;
                }
            }
        }
        Ok(())
    }
    pub(in crate::desktop) fn set_palette(&self, colors: owner::Palette) -> Result<()> {
        let hwnd = self.hwnd()?;
        unsafe {
            if !SetWindowSubclass(hwnd, Some(procedure), ID, 0).as_bool() {
                return Err(Error::from_win32());
            }
        }
        if owner::update(hwnd, colors)? {
            unsafe {
                InvalidateRect(Some(self.hwnd()?), None, true).ok()?;
            }
        }
        Ok(())
    }
}
pub(in crate::desktop) unsafe fn paint(parent: HWND, hwnd: HWND, dc: HDC) -> Option<LRESULT> {
    // Colors are not authorization credentials: still verify the actual parent window and EDIT owner marker, taking over presentation only.
    if dc.is_invalid()
        || GetParent(hwnd).ok() != Some(parent)
        || GetPropW(hwnd, OWNER).is_invalid()
        || !theme::enabled()
    {
        return None;
    }
    let (background, foreground) = field(hwnd);
    Some(theme::brush(dc, background, foreground))
}
unsafe fn field(hwnd: HWND) -> (COLORREF, COLORREF) {
    let c = strip_theme::current().colors();
    let enabled = windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(hwnd).as_bool();
    // Opaque native fields composite alpha against the current field, never the scene image.
    owner::current(hwnd).resolve(bgr(c.field), bgr(if enabled { c.text } else { c.disabled }))
}
pub(super) unsafe fn hint(hwnd: HWND) -> COLORREF {
    if !theme::enabled() {
        return COLORREF(GetSysColor(COLOR_WINDOWTEXT));
    }
    owner::readable(bgr(strip_theme::current().colors().muted), field(hwnd).0)
}
unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        owner::clear(hwnd);
        let _ = RemoveWindowSubclass(hwnd, Some(procedure), ID);
    }
    DefSubclassProc(hwnd, message, wp, lp)
}
