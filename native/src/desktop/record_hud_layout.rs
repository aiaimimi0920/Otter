//! Protected Region Recording 2.0 DIP-accurate layout, two-phase mode switch (Prepare Panel -> Active Capsule),
//! fullscreen-safe placement, and live status sync.
use super::*;
use crate::desktop::modal_shell;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

pub(super) const ID_GRIP: i32 = 21;
pub(super) const ID_DIM_READOUT: i32 = 22;
pub(super) const ID_FULLSCREEN: i32 = 23;
pub(super) const ID_FPS_15: i32 = 24;
pub(super) const ID_FPS_30: i32 = 25;
pub(super) const ID_FPS_60: i32 = 26;
pub(super) const ID_MODE_TRIM: i32 = 27;
pub(super) const ID_MODE_DIRECT: i32 = 28;
pub(super) const ID_DELAY_3S: i32 = 29;
pub(super) const ID_HINT_SUMMARY: i32 = 30;
pub(super) const ID_ACTIVE_READOUT: i32 = 31;
pub(super) const ID_REC_BOARD: i32 = 32;
pub(super) const ID_AUDIO_MUTE: i32 = 33;
pub(super) const ID_AUDIO_SYS: i32 = 34;

pub(super) const PREPARE_W_DIP: i32 = 604;
pub(super) const PREPARE_H_DIP: i32 = 106;
pub(super) const DIVIDER_Y_DIP: i32 = 46;
pub(super) const ACTIVE_W_DIP: i32 = 496;
pub(super) const ACTIVE_H_DIP: i32 = 42;
const SS_OWNERDRAW_STYLE: u32 = 0x0000_000D;

pub(super) fn template() -> Vec<u32> {
    let mut v = Vec::<u16>::new();
    let dw = |v: &mut Vec<u16>, n: u32| v.extend([n as u16, (n >> 16) as u16]);
    let text = |v: &mut Vec<u16>, s: &str| v.extend(s.encode_utf16().chain([0]));
    dw(&mut v, WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_SETFONT as u32);
    dw(&mut v, WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0);
    let chk = BS_CHECKBOX as u32;
    let bvis = BS_OWNERDRAW as u32 | WS_VISIBLE.0 | WS_TABSTOP.0;
    let bhid = BS_OWNERDRAW as u32 | WS_TABSTOP.0;
    let svis = SS_OWNERDRAW_STYLE | WS_VISIBLE.0;
    let tr = ui_text::text;
    let items: &[(u16, u16, i16, i16, u16, u16, u32, &str)] = &[
        // Hidden state/contract controls preserved for worker/hint/status invariants & tests:
        (10, 0x82, -32, -32, 1, 1, 0, ""),
        (11, 0x80, -32, -32, 1, 1, 0, "30 fps"),
        (14, 0x80, -32, -32, 1, 1, 0, tr("record-audio-off")),
        (15, 0x80, -32, -32, 1, 1, chk, tr("record-hints")),
        (17, 0x82, -32, -32, 1, 1, 0, ""),
        (16, 0x82, -32, -32, 1, 1, 0, ""),
        (18, 0x80, -32, -32, 1, 1, chk, tr("record-hint-consent")),
        (19, 0x80, -32, -32, 1, 1, chk, tr("record-direct-mp4")),
        (
            20,
            0x80,
            -32,
            -32,
            1,
            1,
            chk | WS_DISABLED.0,
            tr("record-audio-mic"),
        ),
        // Visible Prepare controls (exact DIP bounds applied in `layout_prepare`):
        (ID_GRIP as u16, 0x82, 4, 4, 8, 16, svis, ""),
        (ID_DIM_READOUT as u16, 0x82, 14, 4, 54, 16, svis, ""),
        (
            ID_FULLSCREEN as u16,
            0x80,
            70,
            4,
            40,
            16,
            bvis,
            tr("record-fullscreen"),
        ),
        (ID_FPS_15 as u16, 0x80, 114, 4, 24, 16, bvis, "15 fps"),
        (ID_FPS_30 as u16, 0x80, 140, 4, 24, 16, bvis, "30 fps"),
        (ID_FPS_60 as u16, 0x80, 166, 4, 24, 16, bvis, "60 fps"),
        (
            ID_MODE_TRIM as u16,
            0x80,
            194,
            4,
            72,
            16,
            bvis,
            tr("record-mode-trim"),
        ),
        (
            ID_MODE_DIRECT as u16,
            0x80,
            268,
            4,
            72,
            16,
            bvis,
            tr("record-mode-direct"),
        ),
        (
            ID_AUDIO_MUTE as u16,
            0x80,
            -32,
            -32,
            1,
            1,
            bhid,
            tr("record-audio-mute-short"),
        ),
        (
            ID_AUDIO_SYS as u16,
            0x80,
            6,
            26,
            84,
            16,
            bvis,
            tr("record-audio-short"),
        ),
        (
            ID_DELAY_3S as u16,
            0x80,
            94,
            26,
            82,
            16,
            bvis,
            tr("record-countdown-3s"),
        ),
        (12, 0x80, 248, 26, 68, 16, bvis, tr("record-start")),
        (2, 0x80, 318, 26, 18, 16, bvis, tr("common-cancel")),
        (ID_HINT_SUMMARY as u16, 0x82, 6, 44, 330, 12, svis, ""),
        // Active-only controls (hidden until recording starts):
        (
            ID_ACTIVE_READOUT as u16,
            0x82,
            16,
            4,
            96,
            16,
            SS_OWNERDRAW_STYLE,
            "",
        ),
        (
            ID_REC_BOARD as u16,
            0x80,
            114,
            4,
            40,
            16,
            bhid,
            tr("record-board-btn"),
        ),
        (13, 0x80, 198, 4, 36, 16, bhid, tr("record-stop")),
    ];
    v.extend([items.len() as u16, 0, 0, 344, 60, 0, 0]);
    text(&mut v, tr("record-title"));
    v.push(9);
    text(&mut v, "Microsoft YaHei UI");
    for &(id, class, x, y, width, height, extra, label) in items {
        if v.len() % 2 != 0 {
            v.push(0);
        }
        dw(&mut v, WS_CHILD.0 | extra);
        dw(&mut v, 0);
        v.extend([x as u16, y as u16, width, height, id, 0xffff, class]);
        text(&mut v, label);
        v.push(0);
    }
    if v.len() % 2 != 0 {
        v.push(0);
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

unsafe fn place_dip(h: HWND, id: i32, x: i32, y: i32, w: i32, hgt: i32, visible: bool) {
    if let Ok(ctl) = GetDlgItem(Some(h), id) {
        let px = |d| modal_shell::px(h, d);
        let _ = SetWindowPos(
            ctl,
            None,
            px(x),
            px(y),
            px(w).max(1),
            px(hgt).max(1),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
        );
        modal_shell::set_child_visible_quiet(ctl, visible);
    }
}

pub(super) unsafe fn layout_prepare(h: HWND) -> Result<()> {
    for (id, x, y, w, hgt) in [
        (ID_GRIP, 10, 10, 14, 28),
        (ID_DIM_READOUT, 28, 10, 98, 28),
        (ID_FULLSCREEN, 130, 10, 66, 28),
        (ID_FPS_15, 208, 10, 42, 28),
        (ID_FPS_30, 252, 10, 42, 28),
        (ID_FPS_60, 296, 10, 42, 28),
        (ID_MODE_TRIM, 350, 10, 121, 28),
        (ID_MODE_DIRECT, 473, 10, 121, 28),
        (ID_AUDIO_SYS, 10, 52, 144, 28),
        (ID_DELAY_3S, 162, 52, 140, 28),
        (12, 444, 52, 116, 28),
        (2, 566, 52, 28, 28),
        (ID_HINT_SUMMARY, 12, 84, 580, 18),
    ] {
        place_dip(h, id, x, y, w, hgt, true);
    }
    for id in [ID_AUDIO_MUTE, ID_ACTIVE_READOUT, ID_REC_BOARD, 13] {
        if let Ok(ctl) = GetDlgItem(Some(h), id) {
            modal_shell::set_child_visible_quiet(ctl, false);
        }
    }
    let mut cur = RECT::default();
    GetWindowRect(h, &mut cur)?;
    SetWindowPos(
        h,
        Some(HWND_TOPMOST),
        cur.left,
        cur.top,
        modal_shell::px(h, PREPARE_W_DIP),
        modal_shell::px(h, PREPARE_H_DIP),
        SWP_NOACTIVATE | SWP_NOREDRAW,
    )
}

pub(super) unsafe fn init(h: HWND, s: &Hud) -> Result<()> {
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
    let mut affinity = 0;
    GetWindowDisplayAffinity(h, &mut affinity)?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err(Error::from(E_ACCESSDENIED));
    }
    modal_shell::install(
        h,
        &[],
        &[],
        &[
            ID_FULLSCREEN,
            ID_FPS_15,
            ID_FPS_30,
            ID_FPS_60,
            ID_MODE_TRIM,
            ID_MODE_DIRECT,
            ID_AUDIO_MUTE,
            ID_AUDIO_SYS,
            ID_DELAY_3S,
            ID_REC_BOARD,
            12,
            13,
            2,
        ],
    )?;
    layout_prepare(h)?;
    modal_shell::segments::register(
        h,
        &[
            &[ID_FPS_15, ID_FPS_30, ID_FPS_60],
            &[ID_MODE_TRIM, ID_MODE_DIRECT],
        ],
    )?;
    if s.window.is_some() {
        if let Ok(fs) = GetDlgItem(Some(h), ID_FULLSCREEN) {
            let _ = EnableWindow(fs, false);
        }
    }
    position(h, s.active_rect(), s.work, s)?;
    badge::install(h, s)?;
    let _ = EnableWindow(GetDlgItem(Some(h), 13)?, false);
    let _ = EnableWindow(GetDlgItem(Some(h), 18)?, false);
    super::controls::set_direct(h, s, false)?;
    if s.ui.interactive.get() {
        let mon = s.ui.monitor_bounds.get().unwrap_or(s.work);
        s.ui.frame_overlay
            .replace(Some(super::frame::FrameOverlay::spawn(
                h,
                s.active_rect(),
                mon,
                s.window.is_none(),
            )?));
    }
    if SetTimer(Some(h), TIMER, HUD_REFRESH_MS, None) == 0 {
        return Err(Error::from_win32());
    }
    status(h, s)?;
    modal_shell::present_atomic(h);
    Ok(())
}

pub(super) unsafe fn position(h: HWND, rect: RECT, work: RECT, s: &Hud) -> Result<()> {
    if s.ui.user_moved.get() || s.ui.collapsed.get() {
        return Ok(());
    }
    let mut bounds = RECT::default();
    GetWindowRect(h, &mut bounds)?;
    let w = (bounds.right - bounds.left).max(1);
    let hgt = (bounds.bottom - bounds.top).max(1);
    let gap = modal_shell::px(h, 8);
    let padded = RECT {
        left: rect.left - gap,
        top: rect.top - gap,
        right: rect.right + gap,
        bottom: rect.bottom + gap,
    };
    let (x, y) = outside(padded, work, w, hgt)
        .or_else(|| outside(rect, work, w, hgt))
        .unwrap_or_else(|| {
            let fx = (work.right - w - modal_shell::px(h, 16)).max(work.left);
            let fy = (work.bottom - hgt - modal_shell::px(h, 16)).max(work.top);
            (fx, fy)
        });
    if (x, y) == (bounds.left, bounds.top) {
        return Ok(());
    }
    SetWindowPos(
        h,
        Some(HWND_TOPMOST),
        x,
        y,
        0,
        0,
        SWP_NOSIZE | SWP_NOACTIVATE,
    )
}

pub(super) unsafe fn enter_active_mode(h: HWND, s: &Hud) -> Result<()> {
    modal_shell::segments::clear(h);
    for id in [
        ID_DIM_READOUT,
        ID_FULLSCREEN,
        ID_FPS_15,
        ID_FPS_30,
        ID_FPS_60,
        ID_MODE_TRIM,
        ID_MODE_DIRECT,
        ID_AUDIO_MUTE,
        ID_AUDIO_SYS,
        ID_DELAY_3S,
        ID_HINT_SUMMARY,
    ] {
        if let Ok(ctl) = GetDlgItem(Some(h), id) {
            modal_shell::set_child_visible_quiet(ctl, false);
        }
    }
    for (id, x, y, w, hgt) in [
        (ID_GRIP, 8, 7, 14, 28),
        (ID_ACTIVE_READOUT, 26, 7, 174, 28),
        (ID_REC_BOARD, 204, 7, 118, 28),
        (12, 328, 7, 60, 28),
        (13, 394, 7, 62, 28),
        (2, 460, 7, 28, 28),
    ] {
        place_dip(h, id, x, y, w, hgt, true);
    }
    let cw = modal_shell::px(h, ACTIVE_W_DIP).max(1);
    let ch = modal_shell::px(h, ACTIVE_H_DIP).max(1);
    s.ui.expanded_size.set((cw, ch));
    let mut cur = RECT::default();
    GetWindowRect(h, &mut cur)?;
    SetWindowPos(
        h,
        Some(HWND_TOPMOST),
        cur.left,
        cur.top,
        cw,
        ch,
        SWP_NOACTIVATE | SWP_NOREDRAW,
    )?;
    position(h, s.active_rect(), s.work, s)?;
    modal_shell::present_atomic(h);
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Status {
    language: ui_text::DisplayLanguage,
    direct: bool,
    fps: u32,
    seconds: u64,
    kib: u64,
}

pub(super) unsafe fn status(h: HWND, s: &Hud) -> Result<()> {
    if let Some(target) = &s.window {
        let rect = window_capture::bounds(target).map_err(fail)?;
        s.ui.live_rect.set(Some(rect));
        if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
            fo.set_rect(rect);
        }
        if let Some(bs) = s.ui.board_session.borrow().as_ref() {
            bs.set_bounds(rect);
        }
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(MonitorFromRect(&rect, MONITOR_DEFAULTTONULL), &mut info).ok()?;
        position(h, rect, info.rcWork, s)?;
    }
    if s.job.borrow().is_some() && !s.ui.collapsed.get() {
        let ms = s.flags.elapsed.load(Ordering::Acquire);
        let paused = s.flags.pause.load(Ordering::Acquire);
        let loopback = s
            .flags
            .audio
            .lock()
            .ok()
            .is_some_and(|a| *a == otter_runtime::record_session::audio::Source::Loopback);
        let tenths_mb = (s.flags.staged.load(Ordering::Relaxed) * 10) / (1024 * 1024);
        let snap = (ms / 100, (ms / 500) % 2 == 0, paused, loopback, tenths_mb);
        if s.ui.last_readout.replace(Some(snap)) != Some(snap) {
            if let Ok(rd) = GetDlgItem(Some(h), ID_ACTIVE_READOUT) {
                let _ = InvalidateRect(Some(rd), None, false);
                let _ = UpdateWindow(rd);
            }
        }
    }
    let value = Status {
        language: ui_text::current_language(),
        direct: s.flags.direct_mp4.load(Ordering::Acquire),
        fps: s.fps.get(),
        seconds: s.flags.elapsed.load(Ordering::Acquire) / 1000,
        kib: s.flags.staged.load(Ordering::Relaxed).div_ceil(1024),
    };
    if s.last_status.get() == Some(value) {
        return Ok(());
    }
    SetDlgItemTextW(
        h,
        10,
        &HSTRING::from(ui_text::format_for(
            value.language,
            if value.direct {
                "record-direct-status"
            } else {
                "record-status"
            },
            &[
                ("seconds", value.seconds.to_string().into()),
                ("fps", value.fps.to_string().into()),
                ("kib", value.kib.to_string().into()),
            ],
        )),
    )?;
    s.last_status.set(Some(value));
    Ok(())
}
