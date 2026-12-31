//! Tile management chrome only. The output HWND and its scene are never attached here.
use super::*;
use crate::desktop::{
    modal_shell::{aa, apply_dark_frame, bgr, px},
    strip_theme,
    tool_panel::font,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DrawTextW, Ellipse, EndPaint, GetStockObject, Polyline, RestoreDC, RoundRect,
    SaveDC, SelectObject, SetBkMode, SetDCPenColor, SetTextColor, DC_PEN, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, NULL_BRUSH, PAINTSTRUCT,
    TRANSPARENT,
};

pub(super) unsafe fn attach(hwnd: HWND, refresh: unsafe fn(HWND)) -> Result<()> {
    // Its lifetime subclass forwards both WM_SETTINGCHANGE and WM_THEMECHANGED.
    strip_theme::modeless::attach_with_refresh(hwnd, refresh)?;
    apply_dark_frame(hwnd);
    font::update(hwnd, GetDpiForWindow(hwnd))
}

/// Size to the intended *client* area even on a monitor with a larger title bar.
pub(super) unsafe fn size(hwnd: HWND, width: i32, height: i32, menu: bool) -> Result<()> {
    let mut r = RECT {
        right: px(hwnd, width),
        bottom: px(hwnd, height),
        ..Default::default()
    };
    AdjustWindowRectExForDpi(
        &mut r,
        WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32),
        menu,
        WS_EX_TOOLWINDOW,
        GetDpiForWindow(hwnd).max(96),
    )?;
    SetWindowPos(
        hwnd,
        None,
        0,
        0,
        r.right - r.left,
        r.bottom - r.top,
        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
    )
}

pub(super) unsafe fn dpi_changed(hwnd: HWND, r: &RECT) -> Result<()> {
    font::update(hwnd, GetDpiForWindow(hwnd))?;
    SetWindowPos(
        hwnd,
        None,
        r.left,
        r.top,
        r.right - r.left,
        r.bottom - r.top,
        SWP_NOZORDER | SWP_NOACTIVATE,
    )
}

pub(super) unsafe fn message(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    status: bool,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if !dc.is_invalid() {
                draw(hwnd, dc, status);
                let _ = EndPaint(hwnd, &ps);
            }
            return LRESULT(0);
        }
        WM_PRINTCLIENT if wp.0 != 0 => {
            draw(hwnd, HDC(wp.0 as _), status);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            font::release(hwnd);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

unsafe fn draw(hwnd: HWND, dc: HDC, status: bool) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
        return;
    }
    let c = strip_theme::current().colors();
    let mut buf = [0u16; 128];
    let len = GetWindowTextW(hwnd, &mut buf) as usize;
    // Keep the complete localized title for the task switcher and accessibility,
    // but do not repeat the app name in the status line below the caption.
    let mut text = &mut buf[..len];
    if let Some(separator) = text.iter().position(|&ch| ch == '·' as u16) {
        text = &mut text[separator + 1..];
    }
    let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
        aa::fill(mem, rc, c.panel);
        if !status && text.iter().copied().eq("Otter Tile".encode_utf16()) {
            return Ok(());
        }
        let old = SelectObject(mem, font::object(hwnd));
        let _ = SetBkMode(mem, TRANSPARENT);
        let _ = SetTextColor(mem, bgr(if status { c.text } else { c.muted }));
        let mut label = RECT {
            left: px(hwnd, 20),
            top: px(hwnd, 4),
            right: rc.right - px(hwnd, 16),
            bottom: rc.bottom.min(px(hwnd, if status { 52 } else { 40 })),
        };
        if status {
            glyph(hwnd, mem, &mut label, Glyph::Waiting, c.text);
        }
        DrawTextW(
            mem,
            text,
            &mut label,
            DT_VCENTER
                | DT_SINGLELINE
                | DT_END_ELLIPSIS
                | DT_NOPREFIX
                | if status { DT_LEFT } else { DT_CENTER },
        );
        SelectObject(mem, old);
        Ok(())
    });
}

pub(super) enum Glyph {
    Pair,
    Waiting,
    Renew,
    Display,
}

/// A fixed, font-independent 14-DIP mark. Borrow the DC only for the paths;
/// labels and status keep their original focus and accessibility semantics.
pub(super) unsafe fn glyph(hwnd: HWND, dc: HDC, label: &mut RECT, glyph: Glyph, ink: u32) {
    let saved = SaveDC(dc);
    if saved == 0 {
        return;
    }
    let x0 = label.left;
    let y0 = (label.top + label.bottom - px(hwnd, 14)) / 2;
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    let pt = |x: i32, y: i32| POINT {
        x: x0 + (x * dpi + 48) / 96,
        y: y0 + (y * dpi + 48) / 96,
    };
    SelectObject(dc, GetStockObject(DC_PEN));
    SelectObject(dc, GetStockObject(NULL_BRUSH));
    SetDCPenColor(dc, bgr(ink));
    match glyph {
        Glyph::Waiting => {
            let (a, b) = (pt(1, 1), pt(13, 13));
            let _ = Ellipse(dc, a.x, a.y, b.x + 1, b.y + 1);
            let _ = Polyline(dc, &[pt(7, 3), pt(7, 7), pt(10, 9)]);
        }
        Glyph::Display => {
            let (a, b) = (pt(1, 2), pt(13, 10));
            let _ = RoundRect(dc, a.x, a.y, b.x + 1, b.y + 1, 3, 3);
            let _ = Polyline(dc, &[pt(7, 10), pt(7, 13)]);
            let _ = Polyline(dc, &[pt(4, 13), pt(11, 13)]);
        }
        Glyph::Renew => {
            let _ = Polyline(
                dc,
                &[
                    pt(7, 1),
                    pt(12, 3),
                    pt(12, 8),
                    pt(10, 11),
                    pt(7, 13),
                    pt(4, 11),
                    pt(2, 8),
                    pt(2, 3),
                    pt(7, 1),
                ],
            );
            let _ = Polyline(dc, &[pt(4, 7), pt(6, 9), pt(10, 5)]);
        }
        Glyph::Pair => {
            let _ = Polyline(
                dc,
                &[
                    pt(6, 4),
                    pt(9, 1),
                    pt(11, 1),
                    pt(13, 3),
                    pt(13, 5),
                    pt(10, 8),
                ],
            );
            let _ = Polyline(
                dc,
                &[
                    pt(8, 10),
                    pt(5, 13),
                    pt(3, 13),
                    pt(1, 11),
                    pt(1, 9),
                    pt(4, 6),
                ],
            );
            let _ = Polyline(dc, &[pt(5, 9), pt(10, 4)]);
        }
    }
    let _ = RestoreDC(dc, saved);
    label.left += px(hwnd, 20);
}
