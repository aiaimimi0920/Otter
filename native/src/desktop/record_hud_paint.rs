//! Right-angle dark-glass owner-draw renderer for Region Recording 2.0 (`Hud`):
//! - Prepare Panel (`#12161D` + `#282D37` crisp right-angle border, segment tracks, `W × H` readout,
//!   explicit `[🔇 不录音 | 🔊 录系统音]` audio segments, clear mode description, `#D9FF38` CTA)
//! - Active Recording Capsule (pulsing dot + `MM:SS.d` + live `🔊/🔇` audio badge + `MB` + `✎ 标注` + `■ 完成`)
use super::{layout::*, *};
use crate::desktop::modal_shell::{self, aa, controls::Style};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_HOTLIGHT, ODS_SELECTED};

pub(super) unsafe fn paint_backdrop(h: HWND, dc: HDC, s: &Hud) {
    let mut rc = RECT::default();
    if GetClientRect(h, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
        return;
    }
    if s.ui.collapsed.get() {
        let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
            aa::fill(mem, rc, 0x12161D);
            let bar_rgb = if s.flags.pause.load(Ordering::Acquire) {
                0xF59E0B
            } else {
                0xEF4444
            };
            let inset = RECT {
                left: rc.left + 2,
                top: rc.top + 2,
                right: (rc.right - 2).max(rc.left + 3),
                bottom: (rc.bottom - 2).max(rc.top + 3),
            };
            aa::fill(mem, inset, bar_rgb);
            Ok(())
        });
        return;
    }
    modal_shell::paint_surface(h, dc, &[], None);
    if s.job.borrow().is_none() {
        let dy = modal_shell::px(h, DIVIDER_Y_DIP);
        let pad = modal_shell::px(h, 10);
        aa::fill(
            dc,
            RECT {
                left: pad,
                top: dy,
                right: (rc.right - pad).max(pad + 1),
                bottom: dy + 1,
            },
            modal_shell::BORDER_CARD,
        );
    }
}

fn item_hot(item: &DRAWITEMSTRUCT) -> bool {
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    !disabled
        && (item.itemState.0 & ODS_HOTLIGHT.0 != 0
            || unsafe { !GetPropW(item.hwndItem, w!("NeuroMini.Button.Hover")).is_invalid() })
}

pub(super) unsafe fn draw_item(h: HWND, s: &Hud, item: &DRAWITEMSTRUCT) -> bool {
    let id = item.CtlID as i32;
    let bg = modal_shell::bg_modal();
    let loopback = s
        .flags
        .audio
        .lock()
        .map(|a| *a == otter_runtime::record_session::audio::Source::Loopback)
        .unwrap_or(false);
    match id {
        ID_GRIP => {
            draw_grip(h, item);
            true
        }
        ID_DIM_READOUT => {
            draw_dim_readout(h, s, item);
            true
        }
        ID_FULLSCREEN => {
            modal_shell::controls::draw(item, Style::Ghost, bg);
            true
        }
        ID_FPS_15 | ID_FPS_30 | ID_FPS_60 => {
            let target = match id {
                ID_FPS_15 => 15,
                ID_FPS_30 => 30,
                _ => 60,
            };
            modal_shell::controls::draw(
                item,
                Style::Segment {
                    active: s.fps.get() == target,
                },
                bg,
            );
            true
        }
        ID_MODE_TRIM | ID_MODE_DIRECT => {
            let direct = s.flags.direct_mp4.load(Ordering::Acquire);
            let active = if id == ID_MODE_DIRECT {
                direct
            } else {
                !direct
            };
            modal_shell::controls::draw(item, Style::Segment { active }, bg);
            true
        }
        ID_AUDIO_MUTE => {
            draw_toggle_card(h, item, !loopback);
            true
        }
        ID_AUDIO_SYS => {
            draw_toggle_card(h, item, loopback);
            true
        }
        ID_DELAY_3S => {
            draw_toggle_card(h, item, s.ui.countdown_enabled.get());
            true
        }
        ID_HINT_SUMMARY => {
            draw_prepare_summary(h, s, loopback, item);
            true
        }
        ID_ACTIVE_READOUT => {
            draw_active_readout(h, s, loopback, item);
            true
        }
        ID_REC_BOARD => {
            let on =
                s.ui.board_session
                    .borrow()
                    .as_ref()
                    .is_some_and(|b| !b.is_closed());
            draw_toggle_card(h, item, on);
            true
        }
        12 => {
            if s.job.borrow().is_none() {
                if let Some(rem) = s.remaining_countdown_secs() {
                    draw_primary_override(h, item, &format!("⏱ {rem}s…"));
                } else {
                    draw_primary_override(h, item, ui_text::text("record-start-cta"));
                }
            } else {
                modal_shell::controls::draw(item, Style::Ghost, bg);
            }
            true
        }
        13 => {
            draw_primary_override(h, item, ui_text::text("record-finish-cta"));
            true
        }
        2 => {
            draw_close_glyph(h, item, s.job.borrow().is_some());
            true
        }
        _ => false,
    }
}

unsafe fn select_font(dc: HDC, h: HWND, bold_weight: bool) -> (HGDIOBJ, Option<HFONT>) {
    let base = SendMessageW(h, WM_GETFONT, None, None);
    let f = if base.0 != 0 {
        HGDIOBJ(base.0 as _)
    } else {
        GetStockObject(DEFAULT_GUI_FONT)
    };
    let old = SelectObject(dc, f);
    if bold_weight {
        let mut lf = LOGFONTW::default();
        if GetObjectW(
            f,
            std::mem::size_of::<LOGFONTW>() as i32,
            Some((&mut lf as *mut LOGFONTW).cast()),
        ) != 0
        {
            lf.lfWeight = 600;
            let hf = CreateFontIndirectW(&lf);
            if !hf.is_invalid() {
                SelectObject(dc, HGDIOBJ(hf.0));
                return (old, Some(hf));
            }
        }
    }
    (old, None)
}

unsafe fn restore_font(dc: HDC, pair: (HGDIOBJ, Option<HFONT>)) {
    let _ = SelectObject(dc, pair.0);
    if let Some(hf) = pair.1 {
        let _ = DeleteObject(HGDIOBJ(hf.0));
    }
}

unsafe fn draw_grip(h: HWND, item: &DRAWITEMSTRUCT) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, modal_shell::bg_modal());
        let dot = modal_shell::px(h, 2).max(2);
        let gap = modal_shell::px(h, 4).max(3);
        let cx = (item.rcItem.left + item.rcItem.right) / 2;
        let cy = (item.rcItem.top + item.rcItem.bottom) / 2;
        for row in -1..=1 {
            for col in 0..=1 {
                let x = cx - gap / 2 + col * gap - dot / 2;
                let y = cy + row * gap - dot / 2;
                aa::fill(
                    dc,
                    RECT {
                        left: x,
                        top: y,
                        right: x + dot,
                        bottom: y + dot,
                    },
                    0x64748B,
                );
            }
        }
        Ok(())
    });
}

unsafe fn draw_dim_readout(h: HWND, s: &Hud, item: &DRAWITEMSTRUCT) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, modal_shell::bg_modal());
        let r = s.active_rect();
        let (w, hgt) = ((r.right - r.left).max(0), (r.bottom - r.top).max(0));
        let txt = if s.window.is_some() {
            format!("⧉ {w}×{hgt}")
        } else {
            format!("{w} × {hgt}")
        };
        let f = select_font(dc, h, true);
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetTextColor(dc, modal_shell::bgr(modal_shell::accent()));
        let mut wide: Vec<u16> = txt.encode_utf16().collect();
        let mut rc = item.rcItem;
        DrawTextW(dc, &mut wide, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
        restore_font(dc, f);
        Ok(())
    });
}

unsafe fn draw_prepare_summary(h: HWND, s: &Hud, loopback: bool, item: &DRAWITEMSTRUCT) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, modal_shell::bg_modal());
        let valid_direct = otter_runtime::capture_target::dimensions(s.active_rect())
            .ok()
            .is_some_and(|(w, hgt)| Session::supports_direct_size([w, hgt]));
        let direct = s.flags.direct_mp4.load(Ordering::Acquire);
        let key = if !valid_direct {
            "record-hint-undersized"
        } else if direct {
            "record-hint-direct"
        } else if loopback {
            "record-hint-trim-audio"
        } else {
            "record-hint-trim-silent"
        };
        let f = select_font(dc, h, false);
        let _ = SetBkMode(dc, TRANSPARENT);
        let fg = if loopback && !direct {
            0x38BDF8
        } else {
            modal_shell::text_muted()
        };
        let _ = SetTextColor(dc, modal_shell::bgr(fg));
        let mut wide: Vec<u16> = ui_text::text(key).encode_utf16().collect();
        let mut rc = item.rcItem;
        DrawTextW(dc, &mut wide, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
        restore_font(dc, f);
        Ok(())
    });
}

unsafe fn draw_active_readout(h: HWND, s: &Hud, loopback: bool, item: &DRAWITEMSTRUCT) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, modal_shell::bg_modal());
        let rc = item.rcItem;
        let paused = s.flags.pause.load(Ordering::Acquire);
        let ms = s.flags.elapsed.load(Ordering::Acquire);
        let dot_rgb = if paused {
            0xF59E0B
        } else if (ms / 500) % 2 == 0 {
            0xEF4444
        } else {
            0x7F1D1D
        };
        let d = modal_shell::px(h, 8).max(6);
        let cy = (rc.top + rc.bottom) / 2;
        aa::rounded(
            dc,
            RECT {
                left: rc.left + 2,
                top: cy - d / 2,
                right: rc.left + 2 + d,
                bottom: cy + (d + 1) / 2,
            },
            d / 2,
            dot_rgb,
            dot_rgb,
        );
        let mins = ms / 60_000;
        let secs = (ms / 1000) % 60;
        let tenths = (ms / 100) % 10;
        let mb = (s.flags.staged.load(Ordering::Relaxed) as f64) / (1024.0 * 1024.0);
        let aud = if loopback { "🔊" } else { "🔇" };
        let label = format!("{mins:02}:{secs:02}.{tenths}  {aud}  {mb:.1}M");
        let f = select_font(dc, h, true);
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetTextColor(dc, modal_shell::bgr(modal_shell::text_main()));
        let mut wide: Vec<u16> = label.encode_utf16().collect();
        let mut trc = RECT {
            left: rc.left + d + modal_shell::px(h, 7),
            ..rc
        };
        DrawTextW(
            dc,
            &mut wide,
            &mut trc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        restore_font(dc, f);
        Ok(())
    });
}

unsafe fn draw_toggle_card(h: HWND, item: &DRAWITEMSTRUCT, on: bool) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, modal_shell::bg_modal());
        let rc = item.rcItem;
        let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
        let hot = item_hot(item);
        let pressed = !disabled && item.itemState.0 & ODS_SELECTED.0 != 0;
        let (card_fill, card_border) = if on && !disabled {
            (0x1E261B, 0x4A5E28)
        } else if hot || pressed {
            (0x232B38, 0x3D485C)
        } else {
            (0x181D26, modal_shell::BORDER_FIELD)
        };
        aa::rounded(dc, rc, modal_shell::px(h, 3), card_fill, card_border);

        let sw_w = modal_shell::px(h, 30);
        let sw_h = modal_shell::px(h, 16);
        let pad_x = modal_shell::px(h, 7);
        let cy = (rc.top + rc.bottom) / 2;
        let track = RECT {
            left: rc.right - pad_x - sw_w,
            top: cy - sw_h / 2,
            right: rc.right - pad_x,
            bottom: cy + (sw_h + 1) / 2,
        };
        let (t_fill, t_border, knob_rgb) = if disabled {
            (
                0x222833,
                modal_shell::BORDER_FIELD,
                modal_shell::text_muted(),
            )
        } else if on {
            (0x354226, modal_shell::accent(), modal_shell::accent())
        } else if hot {
            (0x2D3543, 0x4A5568, modal_shell::text_main())
        } else {
            (0x262D39, 0x384252, 0x9AA3B2)
        };
        aa::rounded(dc, track, sw_h / 2, t_fill, t_border);
        let inset = modal_shell::px(h, 2).max(2);
        let d = (track.bottom - track.top) - inset * 2;
        let kx = if on {
            track.right - inset - d
        } else {
            track.left + inset
        };
        aa::rounded(
            dc,
            RECT {
                left: kx,
                top: track.top + inset,
                right: kx + d,
                bottom: track.top + inset + d,
            },
            d / 2,
            knob_rgb,
            knob_rgb,
        );

        let f = select_font(dc, h, on && !disabled);
        let _ = SetBkMode(dc, TRANSPARENT);
        let fg = if disabled {
            modal_shell::text_muted()
        } else if on {
            modal_shell::text_main()
        } else {
            0xCBD5E1
        };
        let _ = SetTextColor(dc, modal_shell::bgr(fg));
        let mut buf = [0u16; 96];
        let len = GetWindowTextW(item.hwndItem, &mut buf) as usize;
        let mut trc = RECT {
            left: rc.left + pad_x,
            right: (track.left - modal_shell::px(h, 5)).max(rc.left + pad_x),
            ..rc
        };
        DrawTextW(
            dc,
            &mut buf[..len],
            &mut trc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        restore_font(dc, f);
        Ok(())
    });
}

unsafe fn draw_primary_override(h: HWND, item: &DRAWITEMSTRUCT, label: &str) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, modal_shell::bg_modal());
        let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
        let pressed = !disabled && item.itemState.0 & ODS_SELECTED.0 != 0;
        let hot = item_hot(item);
        let (fill, fg) = if disabled {
            (0x2A313D, modal_shell::text_muted())
        } else if pressed {
            (0xBFD92B, 0x11150C)
        } else if hot {
            (0xE6FF66, 0x11150C)
        } else {
            (modal_shell::accent(), 0x11150C)
        };
        aa::rounded(dc, item.rcItem, modal_shell::px(h, 4), fill, fill);
        let f = select_font(dc, h, true);
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetTextColor(dc, modal_shell::bgr(fg));
        let mut wide: Vec<u16> = label.encode_utf16().collect();
        let mut rc = item.rcItem;
        DrawTextW(
            dc,
            &mut wide,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        restore_font(dc, f);
        Ok(())
    });
}

unsafe fn draw_close_glyph(h: HWND, item: &DRAWITEMSTRUCT, danger: bool) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        aa::fill(dc, item.rcItem, modal_shell::bg_modal());
        let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
        let pressed = !disabled && item.itemState.0 & ODS_SELECTED.0 != 0;
        let hot = item_hot(item);
        let (fill, border, fg) = if danger {
            if pressed || hot {
                (0x3D1F26, 0xEF4444, 0xFCA5A5)
            } else {
                (0x2B191E, 0x5C2831, 0xFCA5A5)
            }
        } else if pressed || hot {
            (0x283140, 0x4A5568, modal_shell::text_main())
        } else {
            (
                0x1D232D,
                modal_shell::BORDER_FIELD,
                modal_shell::text_muted(),
            )
        };
        aa::rounded(dc, item.rcItem, modal_shell::px(h, 4), fill, border);
        let f = select_font(dc, h, false);
        let _ = SetBkMode(dc, TRANSPARENT);
        let _ = SetTextColor(dc, modal_shell::bgr(fg));
        let mut wide = [0x2715u16]; // '✕'
        let mut rc = item.rcItem;
        DrawTextW(
            dc,
            &mut wide,
            &mut rc,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        restore_font(dc, f);
        Ok(())
    });
}
