//! Delay HUD and frame windows; build all protected surfaces before arming the timer.
use super::*;
unsafe extern "system" fn border_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if !dc.is_invalid() {
                let mut client = RECT::default();
                let _ = GetClientRect(hwnd, &mut client);
                SetDCBrushColor(dc, SIGNAL);
                FillRect(dc, &client, HBRUSH(GetStockObject(DC_BRUSH).0));
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let _ = RemovePropW(hwnd, w!("NonRudeHWND"));
            let _ = RemoveWindowSubclass(hwnd, Some(border_proc), id);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}

fn bar(client: RECT, dpi: u32) -> RECT {
    let x = crate::capture_loupe_layout::scale(9, dpi);
    RECT {
        left: x,
        right: client.right - x,
        top: client.bottom - 3,
        bottom: client.bottom - 1,
    }
}

// STATIC normally paints its own label synchronously on WM_SETTEXT. Keep the accessible
// title current without ever presenting its default face between two custom frames.
pub(super) unsafe fn refresh(hwnd: HWND, changed: Option<u32>, area: Option<RECT>) -> Result<()> {
    if let Some(seconds) = changed {
        SetWindowTextW(hwnd, &label(seconds, area))?;
        InvalidateRect(Some(hwnd), None, false).ok()
    } else {
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client)?;
        // Windows can expand a small invalidation to the whole layered window. Paint
        // the two solid spans directly; an exposure still reconstructs the full face.
        let dc = GetDC(Some(hwnd));
        if dc.is_invalid() {
            return Err(Error::new(E_FAIL, "Countdown progress DC unavailable"));
        }
        paint_progress(hwnd, dc, client, GetDpiForWindow(hwnd).clamp(96, 768));
        let _ = ReleaseDC(Some(hwnd), dc);
        Ok(())
    }
}

unsafe fn paint_progress(hwnd: HWND, dc: HDC, client: RECT, dpi: u32) {
    use crate::desktop::modal_shell::aa;
    let colors = crate::desktop::strip_theme::current().colors();
    let progress = ACTIVE.with_borrow(|p| {
        let Some(p) = p.as_ref().filter(|p| p.hud.0 == hwnd) else {
            return 1.;
        };
        (p.deadline
            .saturating_duration_since(Instant::now())
            .as_secs_f32()
            / p.duration.as_secs_f32())
        .clamp(0., 1.)
    });
    let track = bar(client, dpi);
    let split = track.left + ((track.right - track.left) as f32 * progress) as i32;

    // Disjoint spans: never erase and redraw the same progress pixels.
    aa::fill(
        dc,
        RECT {
            right: split,
            ..track
        },
        colors.accent,
    );
    aa::fill(
        dc,
        RECT {
            left: split,
            ..track
        },
        colors.panel,
    );
}

unsafe fn paint_badge(hwnd: HWND, dst: HDC) -> Result<()> {
    use crate::desktop::modal_shell::{aa, bgr};
    use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client)?;
    if client.right <= 0 || client.bottom <= 0 {
        return Ok(());
    }
    let dpi = GetDpiForWindow(hwnd).clamp(96, 768);
    let s = |n| crate::capture_loupe_layout::scale(n, dpi);
    let colors = crate::desktop::strip_theme::current().colors();
    // Only whole-second changes and exposure events need a complete, atomic face.
    let buffer = crate::software_dib::Bitmap::new(D2D_SIZE_U {
        width: client.right as u32,
        height: client.bottom as u32,
    })?;
    let dc = buffer.dc();
    aa::rounded(
        dc,
        RECT {
            right: client.right + s(8),
            ..client
        },
        s(8),
        colors.panel,
        colors.edge,
    );
    paint_progress(hwnd, dc, client, dpi);
    let r = s(3);
    let dot = RECT {
        left: s(14) - r,
        right: s(14) + r,
        top: client.bottom / 2 - r,
        bottom: client.bottom / 2 + r,
    };
    aa::rounded(dc, dot, r, colors.accent, colors.accent);
    let old = SelectObject(dc, font::object(hwnd));
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, bgr(colors.text));
    let mut buf = [0u16; 128];
    let len = GetWindowTextW(hwnd, &mut buf) as usize;
    let mut text_rect = RECT {
        left: s(18),
        ..client
    };
    DrawTextW(
        dc,
        &mut buf[..len],
        &mut text_rect,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
    let _ = SelectObject(dc, old);
    BitBlt(
        dst,
        0,
        0,
        client.right,
        client.bottom,
        Some(dc),
        0,
        0,
        SRCCOPY,
    )
}

unsafe extern "system" fn badge_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_SETTEXT => DefWindowProcW(hwnd, msg, wp, lp),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if !dc.is_invalid() {
                if let Err(e) = paint_badge(hwnd, dc) {
                    eprintln!("native-countdown-paint: {e}");
                }
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let _ = RemovePropW(hwnd, w!("NonRudeHWND"));
            font::release(hwnd);
            let _ = RemoveWindowSubclass(hwnd, Some(badge_proc), id);
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(super) unsafe fn verify_refresh(hwnd: HWND, area: Option<RECT>) {
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client).unwrap();
    refresh(hwnd, Some(2), area).unwrap();
    let mut buf = [0u16; 128];
    let n = GetWindowTextW(hwnd, &mut buf) as usize;
    assert_eq!(
        String::from_utf16(&buf[..n]).unwrap(),
        label(2, area).to_string()
    );
    let mut dirty = RECT::default();
    assert!(GetUpdateRect(hwnd, Some(&mut dirty), false).as_bool());
    assert!(dirty.top < client.bottom / 2);
    SendMessageW(hwnd, WM_PAINT, None, None);
    assert!(!GetUpdateRect(hwnd, None, false).as_bool());
    refresh(hwnd, None, area).unwrap();
    assert!(
        !GetUpdateRect(hwnd, None, false).as_bool(),
        "progress must not invalidate the text"
    );
}

unsafe fn overlay_window(text: &HSTRING) -> Result<Window> {
    let w = Window(CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
        w!("STATIC"),
        text,
        WS_DISABLED | WS_POPUP,
        0,
        0,
        1,
        1,
        None,
        None,
        None,
        None,
    )?);
    SetWindowDisplayAffinity(w.0, WDA_EXCLUDEFROMCAPTURE)?;
    Ok(w)
}

pub(super) unsafe fn placement(corner: POINT) -> Result<(RECT, u32)> {
    let monitor = MonitorFromPoint(corner, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    GetMonitorInfoW(monitor, &mut info).ok()?;
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let (mut dx, mut dy) = (96, 96);
    GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy)?;
    Ok((info.rcWork, dx.clamp(96, 768)))
}
// One shared silhouette, split at the hit-test boundary. Windows owns the region on success.
pub(super) unsafe fn corners(hwnd: HWND, w: i32, h: i32, r: i32, left: bool) -> Result<()> {
    let (x1, x2) = if left { (0, w + r) } else { (-r, w) };
    let region = CreateRoundRectRgn(x1, 0, x2 + 1, h + 1, r * 2, r * 2);
    if region.is_invalid() {
        return Err(Error::from_win32());
    }
    if SetWindowRgn(hwnd, Some(region), false) == 0 {
        let _ = DeleteObject(region.into());
        return Err(Error::from_win32());
    }
    Ok(())
}
pub(super) unsafe fn build_overlay(
    area: Option<RECT>,
    seconds: u32,
    corner: POINT,
) -> Result<(Window, close::Button, Option<[Window; 4]>)> {
    if area.is_some_and(|r| r.right <= r.left || r.bottom <= r.top) {
        return Err(Error::from(E_INVALIDARG));
    }
    let (work, dpi) = placement(corner)?;
    let hud = overlay_window(&label(seconds, area))?;
    SetLayeredWindowAttributes(hud.0, COLORREF(0), 255, LWA_ALPHA)?;
    SetWindowSubclass(hud.0, Some(badge_proc), BADGE_SUBCLASS, 0).ok()?;
    SetPropW(hud.0, w!("NonRudeHWND"), Some(HANDLE(1usize as *mut _)))?;
    font::update(hud.0, dpi)?;
    let s = |n| crate::capture_loupe_layout::scale(n, dpi);
    let bw = s(if area.is_some() { 242 } else { 148 });
    let bh = s(32);
    corners(hud.0, bw, bh, s(8), true)?;
    let (bx, by, frame) = if let Some(region) = area {
        let bx = region.left.clamp(
            work.left + s(4),
            (work.right - bw - bh - s(4)).max(work.left + s(4)),
        );
        let above = region.top - bh - s(6);
        let by = if above >= work.top {
            above
        } else {
            region.top + s(6)
        }
        .clamp(work.top, (work.bottom - bh).max(work.top));
        (bx, by, Some(outline(region, s(2).max(2))?))
    } else {
        (
            (work.right - s(12) - bw - bh).max(work.left),
            work.top + s(12),
            None,
        )
    };
    SetWindowPos(
        hud.0,
        Some(HWND_TOPMOST),
        bx,
        by,
        bw,
        bh,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    )?;
    let button = close::create(bx + bw, by, bh)?;
    Ok((hud, button, frame))
}
unsafe fn outline(region: RECT, line: i32) -> Result<[Window; 4]> {
    let strips = [
        (
            region.left.saturating_sub(line),
            region.top.saturating_sub(line),
            region.right.saturating_add(line),
            region.top,
        ),
        (
            region.left.saturating_sub(line),
            region.bottom,
            region.right.saturating_add(line),
            region.bottom.saturating_add(line),
        ),
        (
            region.left.saturating_sub(line),
            region.top,
            region.left,
            region.bottom,
        ),
        (
            region.right,
            region.top,
            region.right.saturating_add(line),
            region.bottom,
        ),
    ];
    let empty = HSTRING::new();
    let mut frame_vec = Vec::with_capacity(4);
    for (l, t, r, b) in strips {
        let strip = overlay_window(&empty)?;
        SetLayeredWindowAttributes(strip.0, COLORREF(0), 240, LWA_ALPHA)?;
        SetWindowSubclass(strip.0, Some(border_proc), BORDER_SUBCLASS, 0).ok()?;
        SetPropW(strip.0, w!("NonRudeHWND"), Some(HANDLE(1usize as *mut _)))?;
        SetWindowPos(
            strip.0,
            Some(HWND_TOPMOST),
            l,
            t,
            (r - l).max(1),
            (b - t).max(1),
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )?;
        frame_vec.push(strip);
    }
    let frame: [Window; 4] = frame_vec
        .try_into()
        .map_err(|_| Error::new(E_FAIL, "Incomplete delayed capture outline"))?;
    Ok(frame)
}
