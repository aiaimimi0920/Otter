//! One protected recording strip, preserving legacy command IDs `10..=20`.
#[path = "record_hud_template.rs"]
mod hud_template;
pub(in crate::desktop::record_entry) use hud_template::template;
pub(in crate::desktop::record_entry) use hud_template::STRIP_W_DIP;
use hud_template::{control_tooltips, place_strip, STRIP_H_DIP};
pub(super) use hud_template::{
    ID_ACTIVE_READOUT, ID_AUDIO_MIC, ID_AUDIO_MUTE, ID_AUDIO_SYS, ID_AUTO_ZOOM, ID_BURNIN_KEYS,
    ID_BURNIN_RIPPLE, ID_DELAY_3S, ID_DIM_READOUT, ID_FOLLOW_CURSOR, ID_FPS_15, ID_FPS_30,
    ID_FPS_60, ID_FULLSCREEN, ID_MODE_DIRECT, ID_MODE_TRIM, ID_MORE, ID_REC_BOARD, ID_REGION,
    ID_WEBCAM_PIP, STRIP_DIVIDERS, STRIP_RECTS,
};

use super::*;
use crate::desktop::modal_shell;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

pub(super) unsafe fn init(h: HWND, s: &Hud) -> Result<()> {
    super::theme::exclude_from_capture(h)?;
    let btns = STRIP_RECTS.map(|(id, ..)| id);
    modal_shell::install(h, &[], &[], &btns)?;
    sync_dpi(h, s)?;
    badge::install(h, s)?;
    let _ = EnableWindow(GetDlgItem(Some(h), 18)?, false);
    let _ = EnableWindow(GetDlgItem(Some(h), 20)?, hints::protected(h).is_ok());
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
    refresh_controls(h, s)
}

pub(super) unsafe fn sync_dpi(h: HWND, s: &Hud) -> Result<()> {
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(h).max(96);
    s.flags
        .dpi_scale_x100
        .store(dpi * 100 / 96, Ordering::Release);
    s.ui.theme.sync_dpi(h);
    place_strip(h);
    if !s.ui.theme.tooltip().is_invalid() {
        refresh_tooltips(h, s);
    }
    modal_shell::apply_dark_frame(h);
    position(
        h,
        s.active_rect(),
        s.ui.work_area.get().unwrap_or(s.work),
        s,
    )?;
    modal_shell::present_atomic(h);
    Ok(())
}

pub(super) fn anchor(rect: RECT, work: RECT, w: i32, h: i32, gap: i32) -> (i32, i32, bool) {
    let x = rect.left.clamp(work.left, (work.right - w).max(work.left));
    let above = rect.top - gap - h;
    let below = above < work.top;
    let top = if below { rect.bottom + gap } else { above };
    (
        x,
        top.clamp(work.top, (work.bottom - h).max(work.top)),
        below,
    )
}

pub(super) unsafe fn position(h: HWND, rect: RECT, work: RECT, s: &Hud) -> Result<()> {
    let px = |dip| modal_shell::px(h, dip);
    let (w, height) = (px(STRIP_W_DIP), px(STRIP_H_DIP));
    let (x, y, below) = anchor(rect, work, w, height, px(8));
    s.ui.docked_bottom.set(below);
    s.ui.work_area.set(Some(work));
    let mut bounds = RECT::default();
    GetWindowRect(h, &mut bounds)?;
    if (x, y, x + w, y + height) != (bounds.left, bounds.top, bounds.right, bounds.bottom) {
        SetWindowPos(h, Some(HWND_TOPMOST), x, y, w, height, SWP_NOACTIVATE)?;
        popup::reposition(h, s);
    }
    Ok(())
}

pub(super) unsafe fn refresh_controls(h: HWND, s: &Hud) -> Result<()> {
    let phase = s.phase();
    let ready = phase == Phase::Ready;
    let live = phase.live();
    let region = s.window.is_none();
    let follow = s.flags.follow_enabled.load(Ordering::Acquire);
    let mic = s.flags.effective_audio_sources().microphone;
    for (id, enabled) in [
        (ID_DIM_READOUT, ready && region),
        (ID_ACTIVE_READOUT, ready),
        (ID_MORE, ready),
        (ID_FULLSCREEN, ready && region),
        (ID_AUTO_ZOOM, ready),
        (ID_FOLLOW_CURSOR, region && (ready || (live && follow))),
        (ID_AUDIO_SYS, ready),
        (ID_AUDIO_MIC, ready || (live && mic)),
        (ID_REC_BOARD, live),
        (13, live),
    ] {
        controls::enable_if_changed(GetDlgItem(Some(h), id)?, enabled);
    }
    if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
        fo.set_countdown(phase == Phase::Countdown);
    }
    refresh_tooltips(h, s);
    controls::sync_excluded_hwnds(h, s);
    modal_shell::present_atomic(h);
    Ok(())
}

pub(super) unsafe fn refresh_tooltips(h: HWND, s: &Hud) {
    let tips = control_tooltips(s);
    s.ui.theme.bind_tooltips(h, &tips);
    for (id, text) in tips {
        let _ = SetDlgItemTextW(h, id, &HSTRING::from(text));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop::record_entry) struct Status {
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
        s.flags.burnin.set_rect(rect);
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
    if s.phase() == Phase::Countdown {
        let _ = InvalidateRect(Some(GetDlgItem(Some(h), ID_ACTIVE_READOUT)?), None, false);
    } else if s.job.borrow().is_some() {
        let ms = s.flags.elapsed.load(Ordering::Acquire);
        let snap = (
            ms / 100,
            (ms / 500) % 2 == 0,
            s.flags.pause.load(Ordering::Acquire),
            s.flags.effective_audio_sources().any(),
            (s.flags.staged.load(Ordering::Relaxed) * 10) / (1024 * 1024),
            s.flags.live_mix.vu() / 40,
        );
        if s.ui.last_readout.replace(Some(snap)) != Some(snap) {
            for ctl_id in [ID_ACTIVE_READOUT, ID_AUDIO_MIC] {
                if let Ok(rd) = GetDlgItem(Some(h), ctl_id) {
                    let _ = InvalidateRect(Some(rd), None, false);
                }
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
    if s.last_status
        .get()
        .is_some_and(|old| old.language != value.language)
    {
        refresh_tooltips(h, s);
        modal_shell::present_atomic(h);
        popup::refresh(s);
    }
    let key = if value.direct {
        "record-direct-status"
    } else {
        "record-status"
    };
    SetDlgItemTextW(
        h,
        10,
        &HSTRING::from(ui_text::format_for3(
            value.language,
            key,
            "seconds",
            value.seconds.to_string(),
            "fps",
            value.fps.to_string(),
            "kib",
            value.kib.to_string(),
        )),
    )?;
    s.last_status.set(Some(value));
    Ok(())
}
