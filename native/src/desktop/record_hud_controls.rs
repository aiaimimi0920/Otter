//! Prepare & live-recording control transitions (`fps`, `direct_mp4`, dual-source audio,
//! mid-recording mic mute, burn-in toggles, countdown, and command dispatch) for `Hud`.
#[path = "record_hud_commands.rs"]
mod hud_commands;
#[path = "record_webcam_menu.rs"]
pub(super) mod webcam_menu;
pub(super) use hud_commands::command;

use super::*;
use crate::desktop::modal_shell;
use otter_runtime::record_session::audio::{AudioSources, Source};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};

pub(super) unsafe fn enable_if_changed(ctl: HWND, enable: bool) {
    if IsWindowEnabled(ctl).as_bool() != enable {
        let _ = EnableWindow(ctl, enable);
    }
}

pub(super) unsafe fn sync_window_target(s: &Hud) {
    if let Some(live_rc) = s
        .window
        .as_ref()
        .and_then(|target| window_capture::bounds(target).ok())
    {
        s.ui.live_rect.set(Some(live_rc));
        s.flags.burnin.set_rect(live_rc);
        if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
            fo.set_rect(live_rc);
        }
    }
}

pub(super) unsafe fn sync_excluded_hwnds(h: HWND, s: &Hud) {
    let fo = s.ui.frame_overlay.borrow();
    let frame_h = fo.as_ref().map_or(0, |f| f.hwnd().0 as isize);
    let raw = |h: HWND| h.0 as isize;
    let board = s.ui.board_session.borrow();
    let countdown = s.ui.countdown_overlay.borrow();
    let preview = s.ui.webcam_preview.borrow();
    let board_h = board.as_ref().map_or(0, |b| raw(b.canvas_hwnd()));
    let cd_h = countdown.as_ref().map_or(0, |c| raw(c.hwnd()));
    let cam_h = preview.as_ref().map_or(0, |p| raw(p.hwnd()));
    s.flags.burnin.set_excluded([
        raw(h),
        frame_h,
        raw(s.ui.popup.hwnd()),
        board_h,
        cd_h,
        cam_h,
        raw(s.ui.theme.tooltip()),
        0,
    ]);
}

pub(super) unsafe fn on_frame_resized(h: HWND, s: &Hud) {
    let rect =
        s.ui.frame_overlay
            .borrow()
            .as_ref()
            .map(frame::FrameOverlay::current_rect);
    if let Some(next) = rect {
        if s.phase() != Phase::Ready || s.window.is_some() {
            return;
        }
        popup::close(s);
        s.ui.live_rect.set(Some(next));
        if s.covers_monitor() {
            s.flags.follow_enabled.store(false, Ordering::Release);
            s.flags.follow_locked.store(false, Ordering::Release);
            if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
                fo.set_follow_guide(false);
            }
        }
        let preview = s.ui.webcam_preview.borrow().clone();
        if let Some(pv) = preview {
            pv.sync_region(next);
        }
        let _ = set_direct(h, s, s.flags.direct_mp4.load(Ordering::Acquire));
        let _ = layout::position(h, next, s.work, s);
        modal_shell::present_atomic(h);
    }
}

pub(super) unsafe fn sync_live_overlays(h: HWND, s: &Hud) {
    let prior = s.active_rect();
    sync_window_target(s);
    webcam_menu::poll(h, s);
    if s.flags.webcam_frame.take_disconnected() {
        s.ui.camera.disconnected();
        webcam_menu::stop_webcam(h, s);
    }
    if s.job.borrow().is_some() {
        if s.window.is_none() && s.flags.follow_enabled.load(Ordering::Acquire) {
            let [ox, oy] = otter_core::record_follow_cursor::unpack_origin(
                s.flags.live_origin.load(Ordering::Acquire),
            );
            let base = s.active_rect();
            let live_rc = RECT {
                left: ox,
                top: oy,
                right: ox + (base.right - base.left),
                bottom: oy + (base.bottom - base.top),
            };
            if live_rc != base {
                s.ui.live_rect.set(Some(live_rc));
                if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
                    fo.set_rect(live_rc);
                }
                if let Some(board) = s.ui.board_session.borrow().as_ref() {
                    board.set_bounds(live_rc);
                }
            }
        }
        if s.ui
            .board_session
            .borrow()
            .as_ref()
            .is_some_and(|b| b.is_closed())
        {
            s.ui.board_session.borrow_mut().take();
            sync_excluded_hwnds(h, s);
            modal_shell::present_atomic(h);
        }
    }
    let next = s.active_rect();
    if next != prior {
        if (next.right - next.left, next.bottom - next.top)
            != (prior.right - prior.left, prior.bottom - prior.top)
        {
            if let Ok(ctl) = GetDlgItem(Some(h), layout::ID_DIM_READOUT) {
                let _ = InvalidateRect(Some(ctl), None, false);
            }
            if s.phase() == Phase::Ready {
                let _ = set_direct(h, s, s.flags.direct_mp4.load(Ordering::Acquire));
                popup::refresh(s);
            }
        }
        let preview = s.ui.webcam_preview.borrow().clone();
        if let Some(pv) = preview {
            pv.sync_region(next);
        }
    }
}

pub(super) fn remove_hook(s: &Hud) {
    let hook = s.ui.burnin_hook.borrow_mut().take();
    drop(hook);
}

pub(super) unsafe fn teardown_overlays(s: &Hud) {
    popup::close(s);
    s.ui.camera.cancel();
    remove_hook(s);
    let webcam = s.ui.webcam_session.take();
    let preview = s.ui.webcam_preview.take();
    drop((webcam, preview));
    drop(s.ui.countdown_overlay.take());
    drop(s.ui.board_session.take());
    drop(s.ui.frame_overlay.take());
    s.flags.burnin.clear();
}

pub(super) unsafe fn cleanup_and_revoke(h: HWND, s: &Hud) {
    teardown_overlays(s);
    consent::clear(h, &s.flags);
    s.flags.burn.end();
    s.hint.revoke(h, &s.flags.proof);
}

pub(super) fn supports_direct(s: &Hud) -> bool {
    otter_runtime::capture_target::dimensions(s.active_rect())
        .ok()
        .is_some_and(|(w, h)| Session::supports_direct_size([w, h]))
}

pub(super) unsafe fn set_direct(h: HWND, s: &Hud, requested: bool) -> Result<()> {
    let valid_size = supports_direct(s);
    let direct = requested && valid_size;
    s.flags.direct_mp4.store(direct, Ordering::Release);
    if direct {
        s.flags.auto_zoom_enabled.store(false, Ordering::Release);
    }
    enable_if_changed(GetDlgItem(Some(h), 19)?, valid_size);
    if let Ok(md) = GetDlgItem(Some(h), layout::ID_MODE_DIRECT) {
        enable_if_changed(md, valid_size);
    }
    SendDlgItemMessageW(h, 19, BM_SETCHECK, WPARAM(direct as usize), LPARAM(0));
    Ok(())
}

pub(super) unsafe fn set_auto_zoom(h: HWND, s: &Hud, enabled: bool) -> Result<()> {
    if enabled && s.flags.direct_mp4.load(Ordering::Acquire) {
        set_direct(h, s, false)?;
    }
    s.flags.auto_zoom_enabled.store(enabled, Ordering::Release);
    Ok(())
}

pub(super) unsafe fn set_fps(h: HWND, s: &Hud, next: u32, prefer_direct_on_60: bool) -> Result<()> {
    s.fps.set(next);
    SetDlgItemTextW(h, 11, &HSTRING::from(format!("{next} fps")))?;
    let want_direct =
        (next == 60 && prefer_direct_on_60) || s.flags.direct_mp4.load(Ordering::Acquire);
    set_direct(h, s, want_direct)?;
    layout::status(h, s)?;
    modal_shell::present_atomic(h);
    Ok(())
}

pub(super) unsafe fn apply_audio_sources(h: HWND, s: &Hud, sources: AudioSources) -> Result<()> {
    *s.flags
        .audio_sources
        .lock()
        .map_err(|_| fail("audio control unavailable"))? = sources;
    *s.flags
        .audio
        .lock()
        .map_err(|_| fail("audio control unavailable"))? = sources.to_legacy_source();
    let key = if sources.loopback {
        "record-audio-system"
    } else {
        "record-audio-off"
    };
    SetDlgItemTextW(h, 14, &HSTRING::from(ui_text::text(key)))?;
    SendDlgItemMessageW(
        h,
        20,
        BM_SETCHECK,
        WPARAM(sources.microphone as usize),
        LPARAM(0),
    );
    if !sources.microphone {
        s.flags.live_mix.set_mic_muted(false);
    }
    layout::status(h, s)?;
    modal_shell::present_atomic(h);
    Ok(())
}

pub(super) unsafe fn toggle_microphone(h: HWND, s: &Hud) -> Result<()> {
    if s.job.borrow().is_some() {
        if s.flags.effective_audio_sources().microphone {
            s.flags
                .live_mix
                .set_mic_muted(!s.flags.live_mix.is_mic_muted());
            layout::refresh_tooltips(h, s);
            modal_shell::present_atomic(h);
        }
        return Ok(());
    }
    hints::protected(h)?;
    let mut cur = s.flags.effective_audio_sources();
    cur.microphone = !cur.microphone;
    apply_audio_sources(h, s, cur)
}

pub(super) unsafe fn start_recording_now(h: HWND, s: &Hud) -> Result<()> {
    hints::protected(h)?;
    popup::close(s);
    drop(s.ui.countdown_overlay.take());
    s.ui.last_readout.set(None);
    for id in [19, 14, 20, 11, layout::ID_AUDIO_MUTE, layout::ID_AUDIO_SYS] {
        if let Ok(ctl) = GetDlgItem(Some(h), id) {
            enable_if_changed(ctl, false);
        }
    }
    let target_rect = s.active_rect();
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(h).max(96);
    s.flags
        .dpi_scale_x100
        .store((dpi * 100) / 96, Ordering::Release);
    s.flags.live_origin.store(
        otter_core::record_follow_cursor::pack_origin(target_rect.left, target_rect.top),
        Ordering::Release,
    );
    s.flags.burnin.set_rect(target_rect);
    s.flags
        .burnin
        .window_relative
        .store(s.window.is_some(), Ordering::Release);
    let follow = s.window.is_none() && s.flags.follow_enabled.load(Ordering::Acquire);
    s.flags
        .burnin
        .follow_hotkey
        .store(follow, Ordering::Release);
    s.flags.burnin.clear();
    if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
        fo.set_follow_guide(false);
        fo.set_recording_state(true, false);
    }
    sync_excluded_hwnds(h, s);
    if s.ui.interactive.get() {
        s.ui.burnin_hook
            .replace(Some(burnin_hook::BurninHook::install(
                h,
                s.flags.burnin.clone(),
            )?));
    }
    s.job.replace(Some(
        (s.launch)(target_rect, s.fps.get(), s.flags.clone()).map_err(fail)?,
    ));
    if follow && s.ui.interactive.get() {
        let _ = SetTimer(Some(h), TIMER, 33, None);
    }
    layout::refresh_controls(h, s)?;
    s.hint.executed(h, &s.flags.proof, COMMAND)?;
    let _ = EnableWindow(GetDlgItem(Some(h), 18)?, true);
    // The worker owns the granted target now; ordinary screenshots use their own picker.
    s.ui.preparing.set(false);
    Ok(())
}
