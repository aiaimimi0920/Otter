//! Per-monitor sizing and native EDIT fonts for the three borderless preferences windows.
use super::{
    preferences_layout::fit_dpi,
    preferences_theme::{px, Fonts},
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, InvalidateRect, MonitorFromRect, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageW, SetWindowPos, HTCAPTION, SWP_NOACTIVATE, SWP_NOZORDER, WM_GETFONT,
    WM_NCLBUTTONDOWN, WM_SETFONT,
};

pub(super) unsafe fn drag(hwnd: HWND, x: i32, y: i32) {
    let mut pt = POINT { x, y };
    if ClientToScreen(hwnd, &mut pt).as_bool() {
        let packed = (pt.y as u16 as u32) << 16 | pt.x as u16 as u32;
        SendMessageW(
            hwnd,
            WM_NCLBUTTONDOWN,
            Some(WPARAM(HTCAPTION as usize)),
            Some(LPARAM(packed as isize)),
        );
    }
}

pub(super) struct Resize {
    pub(super) dpi: u32,
    bounds: RECT,
}

impl Resize {
    pub(super) unsafe fn suggested(
        wp: WPARAM,
        lp: LPARAM,
        width: i32,
        height: i32,
    ) -> Option<Self> {
        let requested = wp.0 as u16 as u32;
        if requested == 0 || lp.0 == 0 {
            return None;
        }
        let rc = *(lp.0 as *const RECT);
        let monitor = MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let work = info.rcWork;
        let dpi = fit_dpi(requested, work, width, height);
        let (w, h) = (px(dpi, width), px(dpi, height));
        let left = rc.left.clamp(work.left, (work.right - w).max(work.left));
        let top = rc.top.clamp(work.top, (work.bottom - h).max(work.top));
        Some(Self {
            dpi,
            bounds: RECT {
                left,
                top,
                right: left + w,
                bottom: top + h,
            },
        })
    }

    pub(super) unsafe fn apply(&self, hwnd: HWND, edits: &[HWND], old: &mut Fonts) {
        let fonts = Fonts::create(self.dpi);
        // Child controls borrow their HFONT. Rebind even hidden tabs before dropping the old set.
        for &edit in edits.iter().filter(|h| !h.is_invalid()) {
            let current = SendMessageW(edit, WM_GETFONT, None, None);
            let font = if current.0 == old.mono.0 as isize {
                fonts.mono
            } else {
                fonts.body
            };
            SendMessageW(
                edit,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
        *old = fonts;
        let b = self.bounds;
        let _ = SetWindowPos(
            hwnd,
            None,
            b.left,
            b.top,
            b.right - b.left,
            b.bottom - b.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
