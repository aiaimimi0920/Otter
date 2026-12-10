//! Protected Region Recording 2.0 DIP-accurate Pin-Strip Prepare Bar (`568×38`)
//! and compact Active Bar (`508×38`) layout, preserving contract IDs `10..=20`.
#[path = "record_hud_template.rs"]
mod hud_template;
pub(in crate::desktop::record_entry) use hud_template::template;
pub(in crate::desktop::record_entry) use hud_template::ACTIVE_W_DIP;
use hud_template::{control_tooltips, place_group, PREPARE_RECTS};
pub(super) use hud_template::{
    outside, ACTIVE_DIVIDERS, ACTIVE_H_DIP, ACTIVE_RECTS, ID_ACTIVE_READOUT, ID_AUDIO_MIC,
    ID_AUDIO_MUTE, ID_AUDIO_SYS, ID_BURNIN_KEYS, ID_BURNIN_RIPPLE, ID_DELAY_3S, ID_FOLLOW_CURSOR,
    ID_FPS_15, ID_FPS_30, ID_FPS_60, ID_FULLSCREEN, ID_GRIP, ID_MODE_DIRECT, ID_MODE_TRIM,
    ID_REC_BOARD, ID_WEBCAM_PIP, PREPARE_DIVIDERS, PREPARE_H_DIP, PREPARE_W_DIP,
};

use super::*;
use crate::desktop::modal_shell;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

pub(super) unsafe fn init(h: HWND, s: &Hud) -> Result<()> {
    SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE)?;
    let mut affinity = 0;
    GetWindowDisplayAffinity(h, &mut affinity)?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err(Error::from(E_ACCESSDENIED));
    }
    s.ui.theme.sync_dpi(h);
    let btns = [
        ID_FULLSCREEN,
        ID_FOLLOW_CURSOR,
        ID_FPS_15,
        ID_FPS_30,
        ID_FPS_60,
        ID_MODE_TRIM,
        ID_MODE_DIRECT,
        ID_AUDIO_SYS,
        ID_AUDIO_MIC,
        ID_WEBCAM_PIP,
        ID_BURNIN_RIPPLE,
        ID_BURNIN_KEYS,
        ID_DELAY_3S,
        ID_REC_BOARD,
        12,
        13,
        2,
    ];
    modal_shell::install(h, &[], &[], &btns)?;
    place_group(h, &PREPARE_RECTS, &[ID_ACTIVE_READOUT, ID_REC_BOARD, 13]);
    let (pw, ph) = (
        modal_shell::px(h, PREPARE_W_DIP),
        modal_shell::px(h, PREPARE_H_DIP),
    );
    let mut cur = RECT::default();
    GetWindowRect(h, &mut cur)?;
    SetWindowPos(
        h,
        Some(HWND_TOPMOST),
        cur.left,
        cur.top,
        pw,
        ph,
        SWP_NOACTIVATE | SWP_NOREDRAW,
    )?;
    super::theme::apply_strip_region(h, pw, ph);
    s.ui.theme.bind_tooltips(h, &control_tooltips(false));
    s.ui.theme
        .bind_tooltips(h, &[(2, ui_text::text("common-cancel"))]);
    if s.window.is_some() {
        for id in [ID_FULLSCREEN, ID_FOLLOW_CURSOR] {
            if let Ok(ctl) = GetDlgItem(Some(h), id) {
                let _ = EnableWindow(ctl, false);
            }
        }
    }
    position(h, s.active_rect(), s.work, s)?;
    badge::install(h, s)?;
    let _ = EnableWindow(GetDlgItem(Some(h), 13)?, false);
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
    modal_shell::present_atomic(h);
    Ok(())
}

pub(super) unsafe fn position(h: HWND, rect: RECT, work: RECT, s: &Hud) -> Result<()> {
    if s.ui.user_moved.get() || s.ui.collapsed.get() {
        return Ok(());
    }
    let mut bounds = RECT::default();
    GetWindowRect(h, &mut bounds)?;
    let (w, hgt) = (
        (bounds.right - bounds.left).max(1),
        (bounds.bottom - bounds.top).max(1),
    );
    let gap = modal_shell::px(h, 14);
    let padded = RECT {
        left: rect.left - gap,
        top: rect.top - gap,
        right: rect.right + gap,
        bottom: rect.bottom + gap,
    };
    let (x, y) = outside(padded, work, w, hgt)
        .or_else(|| outside(rect, work, w, hgt))
        .unwrap_or_else(|| {
            (
                (work.right - w - modal_shell::px(h, 16)).max(work.left),
                (work.bottom - hgt - modal_shell::px(h, 16)).max(work.top),
            )
        });
    if (x, y) != (bounds.left, bounds.top) {
        SetWindowPos(
            h,
            Some(HWND_TOPMOST),
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        )?;
    }
    if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
        fo.sync_header();
    }
    Ok(())
}

pub(super) unsafe fn enter_active_mode(h: HWND, s: &Hud) -> Result<()> {
    place_group(
        h,
        &ACTIVE_RECTS,
        &[
            ID_MODE_TRIM,
            ID_MODE_DIRECT,
            ID_FPS_15,
            ID_FPS_30,
            ID_FPS_60,
            ID_FULLSCREEN,
            ID_DELAY_3S,
        ],
    );
    let (cw, ch) = (
        modal_shell::px(h, ACTIVE_W_DIP).max(1),
        modal_shell::px(h, ACTIVE_H_DIP).max(1),
    );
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
    super::theme::apply_strip_region(h, cw, ch);
    s.ui.theme.bind_tooltips(h, &control_tooltips(true));
    position(h, s.active_rect(), s.work, s)?;
    modal_shell::present_atomic(h);
    Ok(())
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
    if s.job.borrow().is_some() {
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
            if s.ui.collapsed.get() {
                let _ = InvalidateRect(Some(h), None, false);
            } else {
                for ctl_id in [ID_ACTIVE_READOUT, ID_AUDIO_MIC] {
                    if let Ok(rd) = GetDlgItem(Some(h), ctl_id) {
                        let _ = InvalidateRect(Some(rd), None, false);
                    }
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
    let key = if value.direct {
        "record-direct-status"
    } else {
        "record-status"
    };
    SetDlgItemTextW(
        h,
        10,
        &HSTRING::from(ui_text::format_for(
            value.language,
            key,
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
