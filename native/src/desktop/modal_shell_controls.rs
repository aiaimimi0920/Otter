//! Buffered owner-drawn modern controls (header, close, segmented pill, toggle switch,
//! primary/ghost CTA buttons, color swatch, and variable insertion chip) for modals.
use super::*;
use neuro_mini_ui::theme::{Face, Interaction, Style as FaceStyle, SIGNAL};
use windows::core::w;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_HOTLIGHT, ODS_SELECTED,
};
#[path = "modal_swatch.rs"]
mod swatch;
use swatch::{paint_adaptive_swatch, paint_algorithm, paint_swatch};

/// Apply validation ink after the shell selects the correct card/footer brush.
pub(in crate::desktop) unsafe fn danger_label(hwnd: HWND, wp: WPARAM, lp: LPARAM, id: i32) {
    if lp.0 != 0 && GetDlgCtrlID(HWND(lp.0 as _)) == id {
        if let Some(t) = theme(hwnd) {
            let _ = SetTextColor(
                HDC(wp.0 as _),
                bgr(neuro_mini_ui::theme::Feedback::Danger.ink(t)),
            );
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::desktop) enum Style {
    Primary,
    Ghost,
    Danger,
    Pill {
        active: bool,
    },
    Segment {
        active: bool,
    },
    Switch {
        on: bool,
    },
    SwitchCard {
        on: bool,
        note: &'static str,
    },
    InlineSwitch {
        on: bool,
    },
    Chip,
    Swatch {
        rgb: u32,
        active: bool,
    },
    Gradient {
        first: u32,
        last: u32,
        checker: bool,
        active: bool,
    },
    AdaptiveSwatch {
        active: bool,
    },
    Algorithm {
        active: bool,
        detail: &'static str,
        badge: &'static str,
        tone: u32,
    },
}

fn is_hot(item: &DRAWITEMSTRUCT) -> bool {
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    !disabled
        && (item.itemState.0 & ODS_HOTLIGHT.0 != 0
            || unsafe { !GetPropW(item.hwndItem, w!("NeuroMini.Button.Hover")).is_invalid() })
}

unsafe fn select_ui_font(dc: HDC, hwnd: HWND) -> HGDIOBJ {
    let msg = SendMessageW(hwnd, WM_GETFONT, None, None);
    let font = if msg.0 != 0 {
        HGDIOBJ(msg.0 as *mut _)
    } else {
        GetStockObject(DEFAULT_GUI_FONT)
    };
    SelectObject(dc, font)
}

unsafe fn rounded(dc: HDC, rc: RECT, radius: i32, fill_rgb: u32, border_rgb: u32) {
    aa::rounded(dc, rc, radius, fill_rgb, border_rgb);
}

unsafe fn bold(dc: HDC) -> Option<(HFONT, HGDIOBJ)> {
    let source = GetCurrentObject(dc, OBJ_FONT);
    let mut font = LOGFONTW::default();
    if GetObjectW(
        source,
        std::mem::size_of::<LOGFONTW>() as i32,
        Some((&mut font as *mut LOGFONTW).cast()),
    ) == 0
    {
        return None;
    }
    font.lfWeight = 600;
    let font = CreateFontIndirectW(&font);
    (!font.is_invalid()).then(|| (font, SelectObject(dc, HGDIOBJ(font.0))))
}

unsafe fn restore_bold(dc: HDC, font: Option<(HFONT, HGDIOBJ)>) {
    if let Some((font, old)) = font {
        let _ = SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
}

#[path = "modal_shell_header.rs"]
mod header;
pub(in crate::desktop) use header::{draw_close, draw_header};

pub(in crate::desktop) unsafe fn draw(item: &DRAWITEMSTRUCT, style: Style, bg_hint: u32) {
    draw_using(item, style, bg_hint, Graphite::style);
}

pub(in crate::desktop) const EXPORT_INK: u32 = 0x10150e;

// Only export opts in: other modal owners keep the library's palette. Preserve
// native disabled and focus feedback even when the selected face is recolored.
fn export_palette(t: Graphite, face: Face, state: Interaction, focused: bool) -> FaceStyle {
    let mut p = t.style(face, state, focused);
    if state != Interaction::Disabled {
        match face {
            Face::Primary => p.ink = EXPORT_INK,
            Face::Segment { selected: true } | Face::Switch { on: true }
                if t == Graphite::Light =>
            {
                p.fill = 0x232d21;
                p.edge = p.fill;
                p.ink = SIGNAL;
            }
            Face::Segment { selected: true } => {
                p.fill = 0x2b313a;
                p.edge = p.fill;
            }
            _ => {}
        }
    }
    p
}

pub(in crate::desktop) unsafe fn draw_export(item: &DRAWITEMSTRUCT, style: Style, bg_hint: u32) {
    draw_using(item, style, bg_hint, export_palette);
}

type Palette = fn(Graphite, Face, Interaction, bool) -> FaceStyle;

#[cfg(test)]
#[test]
fn export_graphite_selection_keeps_focus_and_disabled_feedback() {
    for (t, fill) in [(Graphite::Light, 0x232d21), (Graphite::Dark, 0x2b313a)] {
        let face = Face::Segment { selected: true };
        let p = export_palette(t, face, Interaction::Idle, true);
        assert_eq!((p.fill, p.ink), (fill, 0xd9ff38));
        assert!(p.focus.is_some());
        let disabled = export_palette(t, face, Interaction::Disabled, true);
        assert_eq!(disabled.ink, t.colors().disabled);
        assert!(disabled.focus.is_none());
    }
    let light = export_palette(
        Graphite::Light,
        Face::Switch { on: true },
        Interaction::Idle,
        false,
    );
    assert_eq!((light.fill, light.ink), (0x232d21, 0xd9ff38));
}

unsafe fn draw_using(item: &DRAWITEMSTRUCT, style: Style, bg_hint: u32, palette: Palette) {
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, item.rcItem, |dc| {
        paint_styled(dc, item, style, bg_hint, palette);
        Ok(())
    });
}

unsafe fn paint_styled(
    dc: HDC,
    item: &DRAWITEMSTRUCT,
    style: Style,
    bg_hint: u32,
    palette: Palette,
) {
    let rc = item.rcItem;
    use neuro_mini_ui::theme::Feedback;
    let theme = theme(item.hwndItem);
    let bg_hint = theme.map_or(bg_hint, |t| t.colors().panel);
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    SetDCBrushColor(
        dc,
        bgr(if matches!(style, Style::Segment { .. }) {
            theme.map_or(segments::TRACK, |t| t.colors().low)
        } else {
            bg_hint
        }),
    );
    FillRect(dc, &rc, brush);

    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    let hot = is_hot(item);
    let pressed = !disabled && item.itemState.0 & ODS_SELECTED.0 != 0;
    let focused = !disabled && item.itemState.0 & ODS_FOCUS.0 != 0;
    let state = if disabled {
        Interaction::Disabled
    } else if pressed {
        Interaction::Pressed
    } else if hot {
        Interaction::Hover
    } else {
        Interaction::Idle
    };
    let r4 = px(item.hwndItem, 4);
    let r5 = px(item.hwndItem, 4);

    let ac = accent();
    let tm = theme.map_or_else(text_main, |t| t.colors().text);
    let mu = theme.map_or_else(text_muted, |t| t.colors().muted);
    let ctrl_bg = neuro_mini_ui::Palette::default().control;
    match style {
        Style::Swatch { rgb, active } => {
            paint_swatch(dc, item, [rgb, rgb], false, active, hot || focused, bg_hint);
            return;
        }
        Style::Gradient {
            first,
            last,
            checker,
            active,
        } => {
            paint_swatch(
                dc,
                item,
                [first, last],
                checker,
                active,
                hot || focused,
                bg_hint,
            );
            return;
        }
        Style::AdaptiveSwatch { active } => {
            paint_adaptive_swatch(dc, item, active, hot || focused, bg_hint);
            return;
        }
        Style::Switch { on } | Style::SwitchCard { on, .. } | Style::InlineSwitch { on } => {
            let inline = matches!(style, Style::InlineSwitch { .. });
            let sw_w = px(item.hwndItem, 34).min(rc.right - rc.left);
            let sw_h = px(item.hwndItem, 18).min(rc.bottom - rc.top);
            let cy = (rc.top + rc.bottom) / 2;
            let x = if inline { rc.left } else { rc.right - sw_w };
            let track = RECT {
                left: x,
                top: cy - sw_h / 2,
                right: x + sw_w,
                bottom: cy + (sw_h + 1) / 2,
            };
            let (t_fill, t_border, knob_rgb) = if let Some(t) = theme {
                let p = palette(t, Face::Switch { on }, state, focused);
                (p.fill, p.focus.map_or(p.edge, |f| f.0), p.ink)
            } else if disabled {
                (ctrl_bg, BORDER_FIELD, mu)
            } else if on {
                (0x354226, ac, ac)
            } else if hot || focused {
                (0x2D3543, 0x4A5568, tm)
            } else {
                (0x282F3B, 0x363F4E, 0x9AA3B2)
            };
            rounded(dc, track, sw_h / 2, t_fill, t_border);
            let inset = px(item.hwndItem, 3).max(2);
            let d = (track.bottom - track.top) - inset * 2;
            let kx = if on {
                track.right - inset - d
            } else {
                track.left + inset
            };
            rounded(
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
            let old_font = select_ui_font(dc, item.hwndItem);
            let _ = SetBkMode(dc, TRANSPARENT);
            let mut text = [0u16; 128];
            let len = GetWindowTextW(item.hwndItem, &mut text) as usize;
            if let Style::SwitchCard { note, .. } = style {
                let right = track.left - px(item.hwndItem, 8);
                if len > 0 && right > rc.left {
                    let weight = bold(dc);
                    let _ = SetTextColor(dc, bgr(if disabled { mu } else { tm }));
                    let mut top_rc = RECT {
                        left: rc.left,
                        top: rc.top,
                        right,
                        bottom: cy + px(item.hwndItem, 2),
                    };
                    DrawTextW(
                        dc,
                        &mut text[..len],
                        &mut top_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                    restore_bold(dc, weight);
                }
                if !note.is_empty() && right > rc.left {
                    let _ = SetTextColor(dc, bgr(mu));
                    let mut sub = note.encode_utf16().collect::<Vec<_>>();
                    let mut bot_rc = RECT {
                        left: rc.left,
                        top: cy,
                        right,
                        bottom: rc.bottom,
                    };
                    DrawTextW(
                        dc,
                        &mut sub,
                        &mut bot_rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
            } else if len > 0 {
                let _ = SetTextColor(dc, bgr(if disabled { mu } else { tm }));
                let mut tr = rc;
                if inline {
                    tr.left = track.right + px(item.hwndItem, 5);
                } else {
                    tr.right = track.left - px(item.hwndItem, 6);
                }
                DrawTextW(
                    dc,
                    &mut text[..len],
                    &mut tr,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
            let _ = SelectObject(dc, old_font);
            return;
        }
        Style::Algorithm {
            active,
            detail,
            badge,
            tone,
        } => {
            paint_algorithm(dc, item, active, detail, badge, tone, hot, focused);
            return;
        }
        _ => {}
    }

    let (fill, border, ink, rad) = match style {
        Style::Primary => {
            if disabled {
                (ctrl_bg, BORDER_FIELD, mu, r5)
            } else if pressed {
                (0xC6EC28, 0xC6EC28, 0x0E120A, r5)
            } else if hot {
                (0xE3FF63, 0xE3FF63, 0x0E120A, r5)
            } else {
                (ac, ac, 0x10140C, r5)
            }
        }
        Style::Ghost => {
            let b = if focused {
                0x526079
            } else if hot || pressed {
                0x455064
            } else {
                BORDER_FIELD
            };
            let f = if disabled {
                0x1E242E
            } else if pressed {
                0x1A2029
            } else if hot {
                0x262E3B
            } else {
                ctrl_bg
            };
            let i = if disabled {
                mu
            } else if hot {
                0xFFFFFF
            } else {
                tm
            };
            (f, b, i, r5)
        }
        Style::Danger if !disabled => (
            if pressed {
                0x381D22
            } else if hot {
                0x43242A
            } else {
                0x2D1A1E
            },
            if focused { 0x7A3A45 } else { 0x5C2B33 },
            0xF87171,
            r5,
        ),
        Style::Danger => (ctrl_bg, BORDER_FIELD, mu, r5),
        Style::Segment { .. } if disabled => (segments::TRACK, segments::TRACK, 0x565F6D, r4),
        Style::Segment { active: true } => (0x2F3925, ac, ac, r4),
        Style::Segment { .. } if hot || focused => (0x222935, 0x343E4F, tm, r4),
        Style::Segment { .. } => (segments::TRACK, segments::TRACK, 0xA6AFBD, r4),
        Style::Pill { active } => {
            if active {
                (0x2F3925, ac, if disabled { mu } else { ac }, r4)
            } else if (hot || focused) && !disabled {
                (0x252C38, 0x3E485B, tm, r4)
            } else {
                (ctrl_bg, 0x282F3C, if disabled { mu } else { 0xA8B2C1 }, r4)
            }
        }
        Style::Chip => {
            if pressed && !disabled {
                (0x1B2219, ac, ac, r4)
            } else if hot && !disabled {
                (0x273024, ac, ac, r4)
            } else {
                (
                    0x1F2530,
                    if focused && !disabled {
                        0x3E485B
                    } else {
                        0x2E3644
                    },
                    if disabled { mu } else { ac },
                    r4,
                )
            }
        }
        _ => unreachable!(),
    };

    let themed = theme.is_some();
    let (fill, border, ink) = if let Some(t) = theme {
        let face = match style {
            Style::Primary => Face::Primary,
            Style::Segment { active } | Style::Pill { active } => {
                Face::Segment { selected: active }
            }
            _ => Face::Secondary,
        };
        let p = palette(t, face, state, focused);
        let ink = match style {
            Style::Danger if !disabled => Feedback::Danger.ink(t),
            Style::Chip if !disabled => t.colors().accent,
            _ => p.ink,
        };
        (p.fill, p.focus.map_or(p.edge, |ring| ring.0), ink)
    } else {
        (fill, border, ink)
    };
    rounded(dc, rc, rad, fill, border);
    if !themed && disabled && matches!(style, Style::Ghost) && rc.right - rc.left > 2 {
        // Preserve the established DRAWITEM disabled sampling contract.
        let _ = SetPixelV(dc, rc.left + 2, rc.top + 1, bgr(ctrl_bg));
    }
    if !themed && focused && matches!(style, Style::Ghost) {
        let _ = SetPixelV(dc, rc.left, rc.top + 1, bgr(0x526079));
    }
    let old_font = select_ui_font(dc, item.hwndItem);
    let weight = matches!(style, Style::Primary).then(|| bold(dc)).flatten();
    let _ = SetBkMode(dc, TRANSPARENT);
    let _ = SetTextColor(dc, bgr(ink));
    let mut text = [0u16; 128];
    let len = GetWindowTextW(item.hwndItem, &mut text) as usize;
    let mut bounds = rc;
    bounds.left += px(item.hwndItem, 4);
    bounds.right -= px(item.hwndItem, 4);
    DrawTextW(
        dc,
        &mut text[..len],
        &mut bounds,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    restore_bold(dc, weight);
    let _ = SelectObject(dc, old_font);
}
