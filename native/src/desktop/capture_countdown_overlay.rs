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
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if !dc.is_invalid() {
                let mut client = RECT::default();
                let _ = GetClientRect(hwnd, &mut client);
                let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
                let colors = crate::desktop::strip_theme::current().colors();
                let accent = crate::desktop::modal_shell::bgr(colors.accent);
                SetDCBrushColor(dc, crate::desktop::modal_shell::bgr(colors.panel));
                FillRect(dc, &client, brush);
                SetDCBrushColor(dc, crate::desktop::modal_shell::bgr(colors.edge));
                FrameRect(dc, &client, brush);
                let old = SelectObject(dc, font::object(hwnd));
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, accent);
                let mut buf = [0u16; 128];
                let len = GetWindowTextW(hwnd, &mut buf) as usize;
                let mut text_rect = client;
                DrawTextW(
                    dc,
                    &mut buf[..len],
                    &mut text_rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                let _ = SelectObject(dc, old);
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

pub(super) unsafe fn build_overlay(
    region: RECT,
    seconds: u32,
) -> Result<(Window, close::Button, [Window; 4])> {
    if region.right <= region.left || region.bottom <= region.top {
        return Err(Error::new(E_INVALIDARG, "Invalid delayed capture region"));
    }
    let corner = POINT {
        x: region.left,
        y: region.top,
    };
    let monitor = MonitorFromPoint(corner, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    GetMonitorInfoW(monitor, &mut info).ok()?;
    let hud = overlay_window(&label(seconds, region))?;
    SetLayeredWindowAttributes(hud.0, COLORREF(0), 242, LWA_ALPHA)?;
    SetWindowSubclass(hud.0, Some(badge_proc), BADGE_SUBCLASS, 0).ok()?;
    SetPropW(hud.0, w!("NonRudeHWND"), Some(HANDLE(1usize as *mut _)))?;
    // The unpositioned badge may still be on another display. Size both targets together.
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let (mut dx, mut dy) = (96, 96);
    let dpi = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() {
        dx
    } else {
        GetDpiForWindow(hud.0)
    }
    .clamp(96, 768);
    font::update(hud.0, dpi)?;
    let s = |n| crate::capture_loupe_layout::scale(n, dpi);
    let bw = s(288);
    let bh = s(30);
    let bx = region.left.clamp(
        info.rcWork.left + s(4),
        (info.rcWork.right - bw - bh - s(4)).max(info.rcWork.left + s(4)),
    );
    let by = if region.top - bh - s(6) >= info.rcWork.top {
        region.top - bh - s(6)
    } else {
        (region.top + s(6)).clamp(
            info.rcWork.top,
            (info.rcWork.bottom - bh).max(info.rcWork.top),
        )
    };
    let line = s(2).max(2);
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
