//! Protected recording strip layout, placement and live time label.
use super::*;
pub(super) fn template() -> Vec<u32> {
    let mut v = Vec::<u16>::new();
    let dw = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let text = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    dw(&mut v, WS_POPUP.0 | WS_BORDER.0 | DS_SETFONT as u32);
    dw(&mut v, WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0);
    v.extend([12, 0, 0, 232, 165, 0, 0]);
    text(&mut v, ui_text::text("record-title"));
    v.push(9);
    text(&mut v, "Segoe UI");
    for (id, class, x, y, width, label) in [
        (10, 0x82, 4, 3, 224, ""),
        (11, 0x80, 4, 23, 55, "30 fps"),
        (12, 0x80, 61, 23, 55, ui_text::text("record-start")),
        (13, 0x80, 118, 23, 54, ui_text::text("record-stop")),
        (2, 0x80, 174, 23, 54, ui_text::text("common-cancel")),
        (14, 0x80, 4, 46, 224, ui_text::text("record-audio-off")),
        (15, 0x80, 4, 82, 114, ui_text::text("record-hints")),
        (17, 0x82, 119, 83, 14, ""),
        (16, 0x82, 135, 83, 93, ""),
        (18, 0x80, 4, 102, 224, ui_text::text("record-hint-consent")),
        (19, 0x80, 4, 123, 224, ui_text::text("record-direct-mp4")),
        (20, 0x80, 4, 144, 224, ui_text::text("record-audio-mic")),
    ] {
        if v.len() % 2 != 0 {
            v.push(0)
        }
        let multiline = match id {
            14 => BS_MULTILINE as u32,
            15 | 18 | 19 => BS_CHECKBOX as u32,
            20 => BS_CHECKBOX as u32 | WS_DISABLED.0,
            _ => 0,
        };
        dw(
            &mut v,
            WS_CHILD.0 | WS_VISIBLE.0 | multiline | if class == 0x80 { WS_TABSTOP.0 } else { 0 },
        );
        dw(&mut v, 0);
        v.extend([
            x,
            y,
            width,
            if id == 14 { 31 } else { 18 },
            id,
            0xffff,
            class,
        ]);
        text(&mut v, label);
        v.push(0);
    }
    if v.len() % 2 != 0 {
        v.push(0)
    }
    v.chunks_exact(2)
        .map(|w| u32::from(w[0]) | (u32::from(w[1]) << 16))
        .collect()
}
pub(super) fn outside(r: RECT, b: RECT, w: i32, h: i32) -> Option<(i32, i32)> {
    let [x, y, right, bottom] = [r.left, r.top, r.right, r.bottom].map(i64::from);
    let [l, t, rr, bb] = [b.left, b.top, b.right, b.bottom].map(i64::from);
    let (w, h) = (i64::from(w), i64::from(h));
    if w <= 0 || h <= 0 || w > rr - l || h > bb - t || x >= right || y >= bottom {
        return None;
    }
    let ax = x.clamp(l, rr - w);
    let ay = y.clamp(t, bb - h);
    [(ax, y - h), (ax, bottom), (x - w, ay), (right, ay)]
        .into_iter()
        .find(|&(x, y)| x >= l && y >= t && x + w <= rr && y + h <= bb)
        .map(|(x, y)| (x as i32, y as i32))
}
pub(super) unsafe fn init(h: HWND, s: &Hud) -> Result<()> {
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
    let mut affinity = 0;
    GetWindowDisplayAffinity(h, &mut affinity)?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err(Error::from(E_ACCESSDENIED));
    }
    position(h, s.rect, s.work)?;
    badge::install(h, s)?;
    let _ = EnableWindow(GetDlgItem(Some(h), 13)?, false);
    let _ = EnableWindow(GetDlgItem(Some(h), 18)?, false);
    let _ = EnableWindow(GetDlgItem(Some(h), 19)?, false);
    if SetTimer(Some(h), TIMER, 100, None) == 0 {
        return Err(Error::from_win32());
    }
    status(h, s)
}
unsafe fn position(h: HWND, rect: RECT, work: RECT) -> Result<()> {
    let mut bounds = RECT::default();
    GetWindowRect(h, &mut bounds)?;
    let (x, y) = outside(
        rect,
        work,
        bounds.right - bounds.left,
        bounds.bottom - bounds.top,
    )
    .ok_or_else(|| fail(ui_text::text("record-no-space")))?;
    if (x, y) == (bounds.left, bounds.top) {
        return Ok(());
    }
    SetWindowPos(
        h,
        None,
        x,
        y,
        0,
        0,
        SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
    )
}
pub(super) unsafe fn status(h: HWND, s: &Hud) -> Result<()> {
    if let Some(target) = &s.window {
        let rect = window_capture::bounds(target).map_err(fail)?;
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(MonitorFromRect(&rect, MONITOR_DEFAULTTONULL), &mut info).ok()?;
        position(h, rect, info.rcWork)?;
    }
    SetDlgItemTextW(
        h,
        10,
        &HSTRING::from(ui_text::format(
            if s.flags.direct_mp4.load(Ordering::Acquire) {
                "record-direct-status"
            } else {
                "record-status"
            },
            &[
                (
                    "seconds",
                    (s.flags.elapsed.load(Ordering::Acquire) / 1000)
                        .to_string()
                        .into(),
                ),
                ("fps", s.fps.get().to_string().into()),
                (
                    "kib",
                    s.flags
                        .staged
                        .load(Ordering::Relaxed)
                        .div_ceil(1024)
                        .to_string()
                        .into(),
                ),
            ],
        )),
    )
}
