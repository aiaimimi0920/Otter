//! HUD command routing and transitions from prepare through stop.
use super::*;
use crate::desktop::overlay_board_window::OverlayWindowSession;

pub(in crate::desktop::record_entry::hud) unsafe fn command(
    h: HWND,
    s: &Hud,
    id: usize,
) -> Result<()> {
    use layout::*;
    if s.closing.get() || (s.flags.finish.load(Ordering::Acquire) && id != 2) {
        return Ok(());
    }
    match id as i32 {
        19 if s.job.borrow().is_none() => {
            set_direct(h, s, !s.flags.direct_mp4.load(Ordering::Acquire))?;
            status(h, s)?;
            modal_shell::present_atomic(h);
        }
        ID_MODE_TRIM | ID_MODE_DIRECT if s.job.borrow().is_none() => {
            set_direct(h, s, id as i32 == ID_MODE_DIRECT)?;
            status(h, s)?;
            modal_shell::present_atomic(h);
        }
        ID_AUTO_ZOOM if s.job.borrow().is_none() => {
            let next = !s.flags.auto_zoom_enabled.load(Ordering::Acquire);
            set_auto_zoom(h, s, next)?;
            status(h, s)?;
            modal_shell::present_atomic(h);
        }
        ID_FULLSCREEN if s.job.borrow().is_none() && s.window.is_none() => {
            let full = s.ui.monitor_bounds.get().unwrap_or(s.work);
            s.flags.follow_enabled.store(false, Ordering::Release);
            s.flags.follow_locked.store(false, Ordering::Release);
            s.ui.live_rect.set(Some(full));
            if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
                fo.set_follow_guide(false);
                fo.set_rect(full);
            }
            let preview = s.ui.webcam_preview.borrow().clone();
            if let Some(pv) = preview {
                pv.sync_region(full);
            }
            set_direct(h, s, s.flags.direct_mp4.load(Ordering::Acquire))?;
            position(h, full, s.work, s)?;
            status(h, s)?;
            modal_shell::present_atomic(h);
        }
        ID_FOLLOW_CURSOR if s.window.is_none() => {
            if s.job.borrow().is_none() {
                let next = !s.flags.follow_enabled.load(Ordering::Acquire);
                s.flags.follow_enabled.store(next, Ordering::Release);
                s.flags.follow_locked.store(false, Ordering::Release);
                if next {
                    let cur = s.active_rect();
                    let mon = s.ui.monitor_bounds.get().unwrap_or(s.work);
                    // The cursor is on a toolbar button, not the subject of the capture.
                    let sh = otter_core::record_follow_cursor::shrink_fullscreen_for_follow(
                        [cur.left, cur.top, cur.right, cur.bottom],
                        [mon.left, mon.top, mon.right, mon.bottom],
                        None,
                    );
                    let shrunk = RECT {
                        left: sh[0],
                        top: sh[1],
                        right: sh[2],
                        bottom: sh[3],
                    };
                    if shrunk != cur {
                        s.ui.live_rect.set(Some(shrunk));
                        if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
                            fo.set_rect(shrunk);
                        }
                        let preview = s.ui.webcam_preview.borrow().clone();
                        if let Some(pv) = preview {
                            pv.sync_region(shrunk);
                        }
                        set_direct(h, s, s.flags.direct_mp4.load(Ordering::Acquire))?;
                        position(h, shrunk, s.work, s)?;
                        status(h, s)?;
                    }
                }
                if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
                    fo.set_follow_guide(next);
                }
                modal_shell::present_atomic(h);
            } else if s.flags.follow_enabled.load(Ordering::Acquire) {
                let locked = !s.flags.follow_locked.fetch_xor(true, Ordering::AcqRel);
                let tip = ui_text::text(if locked {
                    "record-follow-locked"
                } else {
                    "record-follow-cursor"
                });
                s.ui.theme.bind_tooltips(h, &[(ID_FOLLOW_CURSOR, tip)]);
                modal_shell::present_atomic(h);
            }
        }
        ID_WEBCAM_PIP => controls::webcam_menu::toggle_webcam(h, s)?,
        ID_FPS_15 | ID_FPS_30 | ID_FPS_60 if s.job.borrow().is_none() => {
            set_fps(
                h,
                s,
                match id as i32 {
                    ID_FPS_15 => 15,
                    ID_FPS_30 => 30,
                    _ => 60,
                },
                false,
            )?;
        }
        ID_AUDIO_MUTE if s.job.borrow().is_none() => {
            apply_audio_sources(h, s, AudioSources::from_source(Source::Silent))?
        }
        ID_DELAY_3S if s.job.borrow().is_none() => {
            let next = !s.ui.countdown_enabled.get();
            s.ui.countdown_enabled.set(next);
            if !next {
                let overlay = s.ui.countdown_overlay.borrow_mut().take();
                drop(overlay);
                controls::webcam_menu::stop_webcam(h, s);
            }
            modal_shell::present_atomic(h);
        }
        ID_BURNIN_RIPPLE | ID_BURNIN_KEYS => {
            s.flags.burnin.toggle(id as i32 == ID_BURNIN_RIPPLE);
            modal_shell::present_atomic(h);
        }
        ID_REC_BOARD if s.job.borrow().is_some() => {
            if s.ui
                .board_session
                .borrow()
                .as_ref()
                .is_some_and(|b| !b.is_closed())
            {
                let board = s.ui.board_session.borrow_mut().take();
                drop(board);
            } else {
                s.ui.board_session.replace(Some(OverlayWindowSession::spawn(
                    h,
                    s.active_rect(),
                    false,
                    true,
                    false,
                )?));
            }
            sync_excluded_hwnds(h, s);
            modal_shell::present_atomic(h);
        }
        15 => s.hint.toggle(h, &s.flags.proof)?,
        18 if s.job.borrow().is_some() && !s.flags.pause.load(Ordering::Acquire) => {
            consent::click(h, &s.flags)?
        }
        14 | ID_AUDIO_SYS if s.job.borrow().is_none() => {
            let mut cur = s.flags.effective_audio_sources();
            cur.loopback = !cur.loopback;
            apply_audio_sources(h, s, cur)?;
        }
        20 | ID_AUDIO_MIC => toggle_microphone(h, s)?,
        2 => {
            cleanup_and_revoke(h, s);
            s.closing.set(true);
            if let Some(job) = s.job.borrow().as_ref() {
                job.cancel();
            } else {
                DestroyWindow(h)?;
            }
        }
        11 if s.job.borrow().is_none() => {
            set_fps(
                h,
                s,
                match s.fps.get() {
                    15 => 30,
                    30 => 60,
                    _ => 15,
                },
                true,
            )?;
        }
        12 if s.job.borrow().is_none() => {
            if s.ui.countdown_overlay.borrow().is_some() {
                let overlay = s.ui.countdown_overlay.borrow_mut().take();
                drop(overlay);
                modal_shell::present_atomic(h);
            } else if s.ui.countdown_enabled.get() {
                s.ui.countdown_overlay
                    .replace(Some(countdown::CountdownOverlay::spawn(
                        h,
                        s.active_rect(),
                    )?));
                modal_shell::present_atomic(h);
            } else {
                start_recording_now(h, s)?;
            }
        }
        12 => {
            let prev = s.flags.pause.toggle();
            consent::clear(h, &s.flags);
            s.flags.burnin.pause(!prev);
            let _ = EnableWindow(GetDlgItem(Some(h), 18)?, prev);
            s.flags
                .edge(if prev { Edge::Resume } else { Edge::Pause })?;
            let action = ui_text::text(if prev {
                "record-pause"
            } else {
                "record-resume"
            });
            SetDlgItemTextW(h, 12, &HSTRING::from(action))?;
            s.ui.theme.bind_tooltips(h, &[(12, action)]);
            if let Some(fo) = s.ui.frame_overlay.borrow().as_ref() {
                fo.set_recording_state(true, !prev);
            }
            if prev {
                s.hint.executed(h, &s.flags.proof, hints::RESUMED)?;
            } else {
                s.hint.clear(h, &s.flags.proof);
            }
            modal_shell::present_atomic(h);
        }
        13 if s.job.borrow().is_some() => {
            cleanup_and_revoke(h, s);
            let _ = EnableWindow(GetDlgItem(Some(h), 18)?, false);
            s.flags.edge(Edge::Stop)?;
            s.flags.finish.store(true, Ordering::Release);
            let _ = EnableWindow(GetDlgItem(Some(h), 12)?, false);
            modal_shell::present_atomic(h);
        }
        _ => {}
    }
    Ok(())
}
