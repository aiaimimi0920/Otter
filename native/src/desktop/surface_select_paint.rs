//! Draw only the collapsed COMBOBOX area; the system retains selection, popup, keyboard, focus, and UIA ownership.
use super::*;
use crate::desktop::surface_control_colors as colors;
use windows::Win32::UI::{
    Controls::{GetComboBoxInfo, COMBOBOXINFO},
    HiDpi::GetDpiForWindow,
    Shell::DefSubclassProc,
};
struct Saved(HDC, i32);
impl Drop for Saved {
    fn drop(&mut self) {
        unsafe {
            let _ = RestoreDC(self.0, self.1);
        }
    }
}
unsafe fn label(hwnd: HWND) -> Option<Vec<u16>> {
    let index = SendMessageW(hwnd, CB_GETCURSEL, None, None).0;
    text::at(hwnd, index as usize)
}
use neuro_mini_ui::theme::Graphite;
unsafe fn draw(hwnd: HWND, dc: HDC, theme: Option<Graphite>) -> bool {
    let saved = SaveDC(dc);
    if saved == 0 {
        return false;
    }
    let _saved = Saved(dc, saved);
    let mut rect = RECT::default();
    let mut info = COMBOBOXINFO {
        cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32,
        ..Default::default()
    };
    if GetClientRect(hwnd, &mut rect).is_err() || GetComboBoxInfo(hwnd, &mut info).is_err() {
        return false;
    }
    let Some(mut text) = label(hwnd) else {
        return false;
    };
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    let enabled = IsWindowEnabled(hwnd).as_bool();
    let bgr = |rgb: u32| COLORREF(rgb.swap_bytes() >> 8);
    let palette = theme.map(Graphite::colors);
    let background = if enabled && messages::hovered(hwnd) {
        palette.map_or(colors::HOVER, |c| bgr(c.hot))
    } else {
        palette.map_or(colors::BACKGROUND, |c| bgr(c.control))
    };
    let focused = GetFocus() == hwnd;
    let ink = if enabled {
        palette.map_or(colors::TEXT, |c| bgr(c.text))
    } else {
        palette.map_or(colors::MUTED, |c| bgr(c.disabled))
    };
    let (background, ink) = color::normal(hwnd, background, ink, enabled);
    SetDCBrushColor(dc, background);
    FillRect(dc, &rect, brush);
    SetTextColor(dc, ink);
    SetBkMode(dc, TRANSPARENT);
    let font = SendMessageW(hwnd, WM_GETFONT, None, None).0;
    if font != 0 {
        SelectObject(dc, HGDIOBJ(font as *mut _));
    }
    let dpi = GetDpiForWindow(hwnd).clamp(48, 768);
    let pad = ((3 * dpi + 48) / 96) as i32;
    let mut text_rect = info.rcItem;
    text_rect.left += pad;
    text_rect.right -= pad;
    if !text.is_empty() {
        DrawTextW(
            dc,
            &mut text,
            &mut text_rect,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
    // SaveDC restores shared DC pen/brush state; never delete system stock objects.
    SelectObject(dc, GetStockObject(DC_PEN));
    SelectObject(dc, GetStockObject(DC_BRUSH));
    SetDCPenColor(dc, ink);
    SetDCBrushColor(dc, ink);
    let x = (info.rcButton.left + info.rcButton.right) / 2;
    let y = (info.rcButton.top + info.rcButton.bottom) / 2;
    let half = ((4 * dpi + 48) / 96).max(2) as i32;
    let _ = Polygon(
        dc,
        &[
            POINT {
                x: x - half,
                y: y - half / 2,
            },
            POINT {
                x: x + half,
                y: y - half / 2,
            },
            POINT { x, y: y + half / 2 },
        ],
    );
    SetDCBrushColor(
        dc,
        if focused && enabled {
            palette.map_or(colors::FOCUS, |c| bgr(c.accent))
        } else {
            palette.map_or(colors::LINE, |c| bgr(c.edge))
        },
    );
    let thickness = if focused && enabled {
        (2 * dpi).div_ceil(96) as i32
    } else {
        1
    };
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
    true
}
pub(super) unsafe fn message(hwnd: HWND, message: u32, wp: WPARAM) -> Option<LRESULT> {
    message_for(
        hwnd,
        message,
        wp,
        Some(crate::desktop::strip_theme::current()),
    )
}
pub(super) unsafe fn message_for(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    theme: Option<Graphite>,
) -> Option<LRESULT> {
    if !matches!(message, WM_PAINT | WM_PRINTCLIENT | WM_ERASEBKGND) || !colors::enabled() {
        return None;
    }
    if message == WM_ERASEBKGND {
        return Some(LRESULT(1));
    }
    if message == WM_PRINTCLIENT {
        return (wp.0 != 0 && draw(hwnd, HDC(wp.0 as *mut _), theme)).then_some(LRESULT(0));
    }
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    if dc.is_invalid() {
        return None;
    }
    // Direct painting avoids an initial white system background; on failure, fall back to system drawing on the same acquired DC.
    if !draw(hwnd, dc, theme) {
        DefSubclassProc(
            hwnd,
            WM_PRINTCLIENT,
            WPARAM(dc.0 as usize),
            LPARAM((PRF_CLIENT | PRF_ERASEBKGND) as isize),
        );
    }
    let _ = EndPaint(hwnd, &ps);
    Some(LRESULT(0))
}
