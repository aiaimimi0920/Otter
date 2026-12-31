//! Skin just the two UPDOWN faces. Never consume input, set position, or implement repeat.
use super::*;
use crate::desktop::{
    chrome_skin::interaction, modal_shell::bgr, strip_theme, surface_control_colors,
};
use neuro_mini_ui::theme::Face;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, FillRect, FrameRect, GetStockObject, IntersectClipRect, InvalidateRect,
    Polygon, PtInRect, RestoreDC, SaveDC, SelectObject, SetDCBrushColor, DC_BRUSH, HBRUSH, HDC,
    NULL_PEN, PAINTSTRUCT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};

const ID: usize = 0x4f545550;
pub(super) unsafe fn install(hwnd: HWND) -> Result<()> {
    SetWindowSubclass(hwnd, Some(procedure), ID, 0).ok()
}

unsafe fn draw(hwnd: HWND, dc: HDC, hot: usize) -> bool {
    let mut area = RECT::default();
    if dc.is_invalid() || GetClientRect(hwnd, &mut area).is_err() {
        return false;
    }
    let saved = SaveDC(dc);
    if saved == 0 {
        return false;
    }
    IntersectClipRect(dc, 0, 0, area.right, area.bottom);
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    SelectObject(dc, GetStockObject(NULL_PEN));
    SelectObject(dc, GetStockObject(DC_BRUSH));
    let middle = area.bottom / 2;
    let enabled = IsWindowEnabled(hwnd).as_bool();
    let pressed = GetCapture() == hwnd;
    for (part, rect) in [
        (
            1,
            RECT {
                bottom: middle,
                ..area
            },
        ),
        (
            2,
            RECT {
                top: middle,
                ..area
            },
        ),
    ] {
        let state = interaction(enabled, hot == part, hot == part && pressed);
        let style = strip_theme::current().style(Face::Secondary, state, false);
        SetDCBrushColor(dc, bgr(style.fill));
        FillRect(dc, &rect, brush);
        SetDCBrushColor(dc, bgr(style.edge));
        let mut border = rect;
        if part == 2 {
            border.top -= 1;
        }
        FrameRect(dc, &border, brush);
        let x = rect.right / 2;
        let y = (rect.top + rect.bottom) / 2;
        let r = (rect.right / 5).min((rect.bottom - rect.top) / 3);
        if r < 1 {
            continue;
        }
        let offset = (r / 2).max(1) * if part == 1 { 1 } else { -1 };
        SetDCBrushColor(dc, bgr(style.ink));
        let _ = Polygon(
            dc,
            &[
                POINT {
                    x: x - r,
                    y: y + offset,
                },
                POINT {
                    x: x + r,
                    y: y + offset,
                },
                POINT { x, y: y - offset },
            ],
        );
    }
    let _ = RestoreDC(dc, saved);
    true
}

// Ref-data holds only the hovered half. Mouse capture/repeat and all notifications remain native.
unsafe fn hover(hwnd: HWND, lp: LPARAM, previous: usize) -> usize {
    let mut area = RECT::default();
    let p = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    if !IsWindowEnabled(hwnd).as_bool()
        || GetClientRect(hwnd, &mut area).is_err()
        || !PtInRect(&area, p).as_bool()
    {
        return 0;
    }
    if previous == 0 {
        let mut track = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        if TrackMouseEvent(&mut track).is_err() {
            return 0;
        }
    }
    if p.y < area.bottom / 2 {
        1
    } else {
        2
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    hot: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(procedure), ID);
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    if GetPropW(hwnd, OWNER).is_invalid() {
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    if matches!(msg, WM_PAINT | WM_PRINTCLIENT | WM_ERASEBKGND) && surface_control_colors::enabled()
    {
        if msg == WM_ERASEBKGND {
            return LRESULT(1);
        }
        if msg == WM_PRINTCLIENT && draw(hwnd, HDC(wp.0 as _), hot) {
            return LRESULT(0);
        }
        if msg == WM_PAINT {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if !dc.is_invalid() {
                if !draw(hwnd, dc, hot) {
                    DefSubclassProc(
                        hwnd,
                        WM_PRINTCLIENT,
                        WPARAM(dc.0 as usize),
                        LPARAM(PRF_CLIENT as isize),
                    );
                }
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
        }
    }
    let next = match msg {
        WM_MOUSEMOVE | WM_LBUTTONDOWN => hover(hwnd, lp, hot),
        WM_MOUSELEAVE | WM_CANCELMODE | WM_CAPTURECHANGED | WM_ENABLE | WM_SHOWWINDOW => 0,
        _ => hot,
    };
    if next != hot {
        let _ = SetWindowSubclass(hwnd, Some(procedure), ID, next);
    }
    if next != hot || matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONUP | WM_ENABLE) {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}
