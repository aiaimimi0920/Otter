//! Native GDI Slider: DPI-scaled track/thumb/focus, system colors for high contrast, and borrowed stock objects.
use super::*;
use crate::desktop::{
    modal_shell::bgr, strip_theme, surface_control_color, surface_control_colors as colors,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
struct Saved(HDC, i32);
impl Drop for Saved {
    fn drop(&mut self) {
        unsafe {
            let _ = RestoreDC(self.0, self.1);
        }
    }
}
pub(super) unsafe fn track(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    let mut rect = RECT::default();
    GetClientRect(hwnd, &mut rect).ok()?;
    Some(track_geometry(&rect, GetDpiForWindow(hwnd).clamp(48, 768)))
}
fn track_geometry(rect: &RECT, dpi: u32) -> (i32, i32, i32, i32) {
    let radius = ((7 * dpi).div_ceil(96) as i32)
        .min((rect.right / 2).max(1))
        .min((rect.bottom / 2).max(1));
    (
        radius,
        (rect.right - radius).max(radius),
        rect.bottom / 2,
        radius,
    )
}
unsafe fn draw(hwnd: HWND, dc: HDC) -> bool {
    let saved = SaveDC(dc);
    if saved == 0 {
        return false;
    }
    let _saved = Saved(dc, saved);
    let mut rect = RECT::default();
    if GetClientRect(hwnd, &mut rect).is_err() {
        return false;
    }
    IntersectClipRect(dc, rect.left, rect.top, rect.right, rect.bottom);
    let dpi = GetDpiForWindow(hwnd).clamp(48, 768);
    let (left, right, y, radius) = track_geometry(&rect, dpi);
    let enabled = IsWindowEnabled(hwnd).as_bool();
    let (background, rail, ink) = if colors::enabled() {
        let c = strip_theme::current().colors();
        let mut palette = surface_control_color::current(hwnd);
        if !enabled {
            palette.foreground = None;
        }
        let (fill, ink) = palette.resolve(
            bgr(c.panel),
            bgr(if enabled { c.accent } else { c.disabled }),
        );
        (fill, bgr(c.edge), ink)
    } else {
        let gray = COLORREF(GetSysColor(COLOR_GRAYTEXT));
        (
            COLORREF(GetSysColor(COLOR_WINDOW)),
            gray,
            if enabled {
                COLORREF(GetSysColor(COLOR_HIGHLIGHT))
            } else {
                gray
            },
        )
    };
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    SetDCBrushColor(dc, background);
    FillRect(dc, &rect, brush);
    let fraction = (*state(hwnd))
        .range
        .fraction((*state(hwnd)).value)
        .unwrap_or(0.);
    let x = left + ((right - left) as f64 * fraction).round() as i32;
    let half = (radius / 3).max(1);
    SetDCBrushColor(dc, rail);
    FillRect(
        dc,
        &RECT {
            left,
            top: y - half,
            right,
            bottom: y + half,
        },
        brush,
    );
    SetDCBrushColor(dc, ink);
    FillRect(
        dc,
        &RECT {
            left,
            top: y - half,
            right: x,
            bottom: y + half,
        },
        brush,
    );
    SelectObject(dc, GetStockObject(NULL_PEN));
    SelectObject(dc, GetStockObject(DC_BRUSH));
    let _ = Ellipse(dc, x - radius, y - radius, x + radius, y + radius);
    if enabled && GetFocus() == hwnd {
        let thickness = (2 * dpi).div_ceil(96);
        for _ in 0..thickness {
            if rect.right <= rect.left || rect.bottom <= rect.top {
                break;
            }
            FrameRect(dc, &rect, brush);
            rect.left += 1;
            rect.top += 1;
            rect.right -= 1;
            rect.bottom -= 1;
        }
    }
    true
}
pub(super) unsafe fn message(hwnd: HWND, message: u32, wp: WPARAM) -> Option<LRESULT> {
    match message {
        WM_ERASEBKGND => Some(LRESULT(1)),
        WM_PRINTCLIENT if wp.0 != 0 => draw(hwnd, HDC(wp.0 as *mut _)).then_some(LRESULT(0)),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if dc.is_invalid() {
                return None;
            }
            draw(hwnd, dc);
            let _ = EndPaint(hwnd, &ps);
            Some(LRESULT(0))
        }
        _ => None,
    }
}
