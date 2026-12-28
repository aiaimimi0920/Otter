//! Recording controls, timer and collapsed pill use the applied Graphite theme.
#[path = "record_hud_buttons.rs"]
mod hud_buttons;
#[path = "record_hud_icons.rs"]
mod icons;
use icons::{draw_icon, HudIcon};

use super::{layout::*, *};
use crate::desktop::modal_shell::{self, aa};
use hud_buttons::{
    draw_close_btn, draw_fps_chip, draw_grip, draw_icon_btn, draw_label, draw_mic_btn,
    draw_record_cta, draw_stop_cta,
};
use neuro_mini_ui::theme::Feedback;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_DISABLED};

unsafe fn draw_rec_dot(h: HWND, dc: HDC, left: i32, cy: i32, ms: u64, paused: bool) -> i32 {
    let t = appearance::current();
    let dot_rgb = if paused {
        appearance::paused()
    } else if (ms / 500) % 2 == 0 {
        Feedback::Danger.mark()
    } else {
        aa::mix(t.colors().panel, Feedback::Danger.ink(t), 3, 5)
    };
    let d = modal_shell::px(h, 7).max(5);
    aa::rounded(
        dc,
        RECT {
            left,
            top: cy - d / 2,
            right: left + d,
            bottom: cy + (d + 1) / 2,
        },
        d / 2,
        dot_rgb,
        dot_rgb,
    );
    d
}

pub(super) unsafe fn paint_backdrop(h: HWND, dc: HDC, s: &Hud) {
    let mut rc = RECT::default();
    if GetClientRect(h, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
        return;
    }
    if s.ui.collapsed.get() {
        paint_collapsed_pill(h, dc, rc, s);
        return;
    }
    let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
        aa::fill(mem, rc, appearance::current().colors().edge);
        aa::fill(mem, aa::inset(rc, 1), appearance::current().colors().panel);
        for dx in STRIP_DIVIDERS {
            let cx = modal_shell::px(h, dx);
            let y0 = modal_shell::px(h, 11);
            aa::fill(
                mem,
                RECT {
                    left: cx,
                    top: y0,
                    right: cx + 1,
                    bottom: (rc.bottom - y0).max(y0 + 2),
                },
                appearance::current().colors().line,
            );
        }
        Ok(())
    });
}

unsafe fn draw_collapsed_mic(mem: HDC, cx: i32, cy: i32, sz: i32, on: bool, ink: u32) {
    let ibox = RECT {
        left: cx - sz / 2,
        top: cy - sz / 2,
        right: cx + (sz + 1) / 2,
        bottom: cy + (sz + 1) / 2,
    };
    let _ = draw_icon(
        mem,
        ibox,
        HudIcon::Mic { on },
        ink,
        appearance::current().colors().panel,
    );
}

unsafe fn paint_collapsed_pill(h: HWND, dc: HDC, rc: RECT, s: &Hud) {
    let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
        let paused = s.flags.pause.load(Ordering::Acquire);
        let border = if paused {
            appearance::paused()
        } else {
            appearance::current().colors().accent
        };
        aa::fill(mem, rc, border);
        aa::fill(mem, aa::inset(rc, 1), appearance::current().colors().panel);
        let ms = s.flags.elapsed.load(Ordering::Acquire);
        let time_str = format!("{:02}:{:02}", ms / 60_000, (ms / 1000) % 60);
        let has_mic = s.flags.effective_audio_sources().microphone;
        let mic_on = has_mic && !s.flags.live_mix.is_mic_muted();
        let mic_ink = if mic_on {
            appearance::current().colors().accent
        } else {
            appearance::current().colors().muted
        };
        let vertical = (rc.bottom - rc.top) > modal_shell::px(h, 30);
        let old = s.ui.theme.select_mono(mem, h);
        if vertical && has_mic {
            let mid = (rc.top + rc.bottom) / 2 + modal_shell::px(h, 2);
            let pad = modal_shell::px(h, 7);
            let d = draw_rec_dot(h, mem, pad, (rc.top + mid) / 2, ms, paused);
            let trc = RECT {
                left: pad + d + modal_shell::px(h, 4),
                right: rc.right - modal_shell::px(h, 4),
                bottom: mid,
                ..rc
            };
            draw_label(
                mem,
                trc,
                &time_str,
                appearance::current().colors().text,
                DT_LEFT,
            );
            draw_collapsed_mic(
                mem,
                (rc.left + rc.right) / 2,
                (mid + rc.bottom) / 2,
                modal_shell::px(h, 15),
                mic_on,
                mic_ink,
            );
        } else {
            let (pad, cy) = (modal_shell::px(h, 8), (rc.top + rc.bottom) / 2);
            let d = draw_rec_dot(h, mem, pad, cy, ms, paused);
            let r_pad = modal_shell::px(h, if has_mic { 22 } else { 6 });
            let trc = RECT {
                left: pad + d + modal_shell::px(h, 5),
                right: (rc.right - r_pad).max(pad + d + 8),
                ..rc
            };
            draw_label(
                mem,
                trc,
                &time_str,
                appearance::current().colors().text,
                DT_LEFT,
            );
            if has_mic {
                let sz = modal_shell::px(h, 16);
                draw_collapsed_mic(mem, rc.right - pad - sz / 2, cy, sz, mic_on, mic_ink);
            }
        }
        let _ = SelectObject(mem, old);
        Ok(())
    });
}

pub(super) unsafe fn draw_item(h: HWND, s: &Hud, item: &DRAWITEMSTRUCT) -> bool {
    let (id, active_rec) = (item.CtlID as i32, s.job.borrow().is_some());
    let sources = s.flags.effective_audio_sources();
    let direct = s.flags.direct_mp4.load(Ordering::Acquire);
    match id {
        ID_GRIP => draw_grip(h, item),
        ID_ACTIVE_READOUT => draw_active_readout(h, s, item),
        ID_MODE_TRIM => draw_icon_btn(h, item, HudIcon::Trim, !direct),
        ID_MODE_DIRECT => draw_icon_btn(h, item, HudIcon::DirectMp4, direct),
        ID_AUTO_ZOOM => draw_icon_btn(
            h,
            item,
            HudIcon::AutoZoom,
            s.flags.auto_zoom_enabled.load(Ordering::Acquire) && !direct,
        ),
        ID_FPS_15 => draw_fps_chip(h, s, item, s.fps.get() == 15),
        ID_FPS_30 => draw_fps_chip(h, s, item, s.fps.get() == 30),
        ID_FPS_60 => draw_fps_chip(h, s, item, s.fps.get() == 60),
        ID_FULLSCREEN => draw_icon_btn(h, item, HudIcon::Fullscreen, false),
        ID_FOLLOW_CURSOR => {
            let enabled = s.flags.follow_enabled.load(Ordering::Acquire);
            let locked = enabled && s.flags.follow_locked.load(Ordering::Acquire);
            draw_icon_btn(h, item, HudIcon::FollowCursor { locked }, enabled);
        }
        ID_AUDIO_SYS => draw_icon_btn(
            h,
            item,
            HudIcon::Speaker {
                on: sources.loopback,
            },
            sources.loopback,
        ),
        ID_AUDIO_MIC => {
            let muted = s.flags.live_mix.is_mic_muted();
            draw_mic_btn(h, s, item, sources.microphone, muted);
        }
        ID_WEBCAM_PIP => {
            let on = s.flags.webcam_frame.is_active();
            draw_icon_btn(h, item, HudIcon::Webcam { on }, on);
        }
        ID_BURNIN_RIPPLE => draw_icon_btn(
            h,
            item,
            HudIcon::Ripple,
            s.flags.burnin.ripples_enabled.load(Ordering::Acquire),
        ),
        ID_BURNIN_KEYS => draw_icon_btn(
            h,
            item,
            HudIcon::Keycap,
            s.flags.burnin.keycast_enabled.load(Ordering::Acquire),
        ),
        ID_DELAY_3S => draw_icon_btn(h, item, HudIcon::Timer3s, s.ui.countdown_enabled.get()),
        ID_REC_BOARD => draw_icon_btn(
            h,
            item,
            HudIcon::BoardPen,
            s.ui.board_session
                .borrow()
                .as_ref()
                .is_some_and(|b| !b.is_closed()),
        ),
        12 if !active_rec => draw_record_cta(h, s, item, s.ui.countdown_overlay.borrow().is_some()),
        12 => {
            let paused = s.flags.pause.load(Ordering::Acquire);
            let icon = if paused {
                HudIcon::Play
            } else {
                HudIcon::Pause
            };
            draw_icon_btn(h, item, icon, paused);
        }
        13 => draw_stop_cta(h, s, item),
        2 => draw_close_btn(h, item, active_rec),
        _ => return false,
    }
    true
}

unsafe fn draw_active_readout(h: HWND, s: &Hud, item: &DRAWITEMSTRUCT) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, appearance::current().colors().panel);
        let rc = item.rcItem;
        let ms = s.flags.elapsed.load(Ordering::Acquire);
        let d = draw_rec_dot(
            h,
            dc,
            rc.left + 2,
            (rc.top + rc.bottom) / 2,
            ms,
            s.flags.pause.load(Ordering::Acquire),
        );
        let mb = (s.flags.staged.load(Ordering::Relaxed) as f64) / (1024.0 * 1024.0);
        let label = format!("{:02}:{:02} · {mb:.1} MB", ms / 60_000, (ms / 1000) % 60);
        let old = s.ui.theme.select_mono(dc, h);
        draw_label(
            dc,
            RECT {
                left: rc.left + d + modal_shell::px(h, 6),
                ..rc
            },
            &label,
            appearance::current().colors().text,
            DT_LEFT,
        );
        let _ = SelectObject(dc, old);
        Ok(())
    });
}
