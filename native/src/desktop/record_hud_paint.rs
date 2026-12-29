//! A constant Graphite shell with two readouts and eleven icon-only buttons.
#[path = "record_hud_buttons.rs"]
mod hud_buttons;
#[path = "record_hud_icons.rs"]
mod icons;
use super::{layout::*, *};
use crate::desktop::modal_shell::aa;
use icons::{draw_icon, HudIcon};
use neuro_mini_ui::theme::{Feedback, Interaction};

pub(super) unsafe fn label(dc: HDC, mut rc: RECT, text: &str, fg: u32, flags: DRAW_TEXT_FORMAT) {
    let _ = SetBkMode(dc, TRANSPARENT);
    let _ = SetTextColor(dc, modal_shell::bgr(fg));
    let mut wide: Vec<_> = text.encode_utf16().collect();
    DrawTextW(
        dc,
        &mut wide,
        &mut rc,
        flags | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
    );
}

pub(super) unsafe fn arrow(dc: HDC, x: i32, y: i32, r: i32, ink: u32) {
    for row in 0..r {
        let span = r - row;
        let top = y - r / 2 + row;
        aa::fill(
            dc,
            RECT {
                left: x - span,
                right: x + span,
                top,
                bottom: top + 1,
            },
            ink,
        );
    }
}

pub(super) unsafe fn paint_backdrop(h: HWND, dc: HDC, _s: &Hud) {
    let mut rc = RECT::default();
    if GetClientRect(h, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
        return;
    }
    let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
        let c = appearance::current().colors();
        aa::fill(mem, rc, c.edge);
        aa::fill(mem, aa::inset(rc, 1), c.panel);
        for dx in STRIP_DIVIDERS {
            let left = modal_shell::px(h, dx);
            let top = modal_shell::px(h, 10);
            aa::fill(
                mem,
                RECT {
                    left,
                    top,
                    right: left + 1,
                    bottom: rc.bottom - top,
                },
                c.line,
            );
        }
        Ok(())
    });
}

pub(super) unsafe fn draw_item(h: HWND, s: &Hud, item: &DRAWITEMSTRUCT) -> bool {
    let id = item.CtlID as i32;
    let phase = s.phase();
    let sources = s.flags.effective_audio_sources();
    let (icon, on) = match id {
        ID_DIM_READOUT | ID_ACTIVE_READOUT => {
            readout(h, s, item, id == ID_DIM_READOUT);
            return true;
        }
        ID_FOLLOW_CURSOR => {
            let enabled = s.flags.follow_enabled.load(Ordering::Acquire);
            let locked = enabled && s.flags.follow_locked.load(Ordering::Acquire);
            (HudIcon::FollowCursor { locked }, enabled)
        }
        ID_AUDIO_SYS => (
            HudIcon::Speaker {
                on: sources.loopback,
            },
            sources.loopback,
        ),
        ID_AUDIO_MIC => {
            let on = sources.microphone && !s.flags.live_mix.is_mic_muted();
            (HudIcon::Mic { on }, on)
        }
        ID_WEBCAM_PIP => {
            let on = s.flags.webcam_frame.is_active();
            (HudIcon::Webcam { on }, on)
        }
        ID_BURNIN_RIPPLE => (
            HudIcon::Ripple,
            s.flags.burnin.ripples_enabled.load(Ordering::Acquire),
        ),
        ID_BURNIN_KEYS => (
            HudIcon::Keycap,
            s.flags.burnin.keycast_enabled.load(Ordering::Acquire),
        ),
        ID_REC_BOARD => (
            HudIcon::BoardPen,
            s.ui.board_session
                .borrow()
                .as_ref()
                .is_some_and(|b| !b.is_closed()),
        ),
        ID_MORE => (HudIcon::More, false),
        12 => (
            match phase {
                Phase::Ready => HudIcon::Record,
                Phase::Countdown => HudIcon::Close,
                Phase::Recording => HudIcon::Pause,
                Phase::Paused => HudIcon::Play,
            },
            false,
        ),
        13 => (HudIcon::Stop, false),
        2 => (HudIcon::Close, false),
        _ => return false,
    };
    hud_buttons::icon_button(h, s, item, icon, on || s.ui.popup.matches(id));
    true
}

pub(super) fn dimensions(s: &Hud) -> String {
    let r = s.active_rect();
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if s.fullscreen() {
        format!("{} {w}×{h}", ui_text::text("record-hud-full-short"))
    } else {
        format!("{w} × {h}")
    }
}

pub(super) fn summary(s: &Hud) -> String {
    match s.phase() {
        Phase::Ready => {
            let key = if s.flags.direct_mp4.load(Ordering::Acquire) {
                "record-mode-direct-short"
            } else {
                "record-mode-trim-short"
            };
            format!("{} · {}", ui_text::text(key), s.fps.get())
        }
        Phase::Countdown => format!(
            "{:02}s",
            s.ui.countdown_overlay
                .borrow()
                .as_ref()
                .map_or(0, countdown::CountdownOverlay::seconds_left)
        ),
        phase => {
            let ms = s.flags.elapsed.load(Ordering::Acquire);
            let time = format!("{:02}:{:02}", ms / 60_000, ms / 1000 % 60);
            if phase == Phase::Paused {
                return time;
            }
            let mb = s.flags.staged.load(Ordering::Relaxed) as f64 / (1024.0 * 1024.0);
            if mb >= 100.0 {
                format!("{time} · {mb:.0}M")
            } else {
                format!("{time} · {mb:.1}M")
            }
        }
    }
}

unsafe fn readout(h: HWND, s: &Hud, item: &DRAWITEMSTRUCT, dimensions_slot: bool) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        let t = appearance::current();
        let c = t.colors();
        let px = |d| modal_shell::px(h, d);
        let phase = s.phase();
        let interactive =
            appearance::interaction(item) != Interaction::Disabled && phase == Phase::Ready;
        let highlight = interactive
            && (s.ui.popup.matches(item.CtlID as i32)
                || matches!(
                    appearance::interaction(item),
                    Interaction::Hover | Interaction::Pressed
                ));
        let face = aa::inset(item.rcItem, px(1));
        let mut rc = aa::inset(face, px(3));
        let cy = (rc.top + rc.bottom) / 2;
        let edge = if highlight {
            c.accent
        } else if phase == Phase::Paused && !dimensions_slot {
            appearance::paused()
        } else {
            c.line
        };
        aa::fill(dc, item.rcItem, c.panel);
        aa::rounded(dc, face, px(5), c.low, edge);
        if interactive {
            arrow(dc, rc.right - px(5), cy, px(3), c.muted);
            rc.right -= px(11);
        }
        let mut fg = c.text;
        let text = if dimensions_slot {
            if !interactive {
                fg = c.muted;
            }
            dimensions(s)
        } else {
            match phase {
                Phase::Countdown => fg = Feedback::Danger.ink(t),
                Phase::Recording => {
                    let pulse = s.flags.elapsed.load(Ordering::Acquire) / 500 % 2 == 0;
                    let dot = if pulse {
                        Feedback::Danger.mark()
                    } else {
                        aa::mix(c.panel, Feedback::Danger.ink(t), 3, 5)
                    };
                    let r = px(3);
                    aa::rounded(
                        dc,
                        RECT {
                            left: rc.left + px(1),
                            right: rc.left + px(1) + 2 * r,
                            top: cy - r,
                            bottom: cy + r,
                        },
                        r,
                        dot,
                        dot,
                    );
                    rc.left += px(9);
                }
                Phase::Paused => {
                    fg = appearance::paused();
                    let icon = RECT {
                        left: rc.left + px(15),
                        right: rc.left + px(29),
                        top: cy - px(7),
                        bottom: cy + px(7),
                    };
                    draw_icon(dc, icon, HudIcon::Pause, fg, c.low);
                    rc.left += px(17);
                }
                _ => {}
            }
            summary(s)
        };
        let old = if dimensions_slot && s.fullscreen() {
            s.ui.theme.select_compact(dc, h)
        } else if phase.live() {
            s.ui.theme.select_mono(dc, h)
        } else {
            s.ui.theme.select_bold(dc, h)
        };
        let wide: Vec<_> = text.encode_utf16().collect();
        let mut extent = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &wide, &mut extent);
        if extent.cx > rc.right - rc.left {
            s.ui.theme.select_compact(dc, h);
        }
        label(dc, rc, &text, fg, DT_CENTER);
        let _ = SelectObject(dc, old);
        Ok(())
    });
}
