//! UI-only paint; driver probing and command dispatch never run in WM_PAINT.
use super::super::paint::{arrow, label};
use super::*;
use crate::desktop::modal_shell::aa;
use rows::Kind;

pub(super) unsafe fn paint(hwnd: HWND, dc: HDC, s: &Hud) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() {
        return;
    }
    let _ = neuro_mini_ui::paint_batch::control(dc, rc, |mem| {
        let c = appearance::current().colors();
        let px = |d| modal_shell::px(hwnd, d);
        aa::fill(mem, rc, c.edge);
        aa::fill(mem, aa::inset(rc, 1), c.panel);
        let old = s.ui.theme.select_regular(mem, hwnd);
        let popup = &s.ui.popup;
        let mut last_row = None;
        for item in popup.model.borrow().iter() {
            if last_row
                .replace(item.rc.top)
                .is_some_and(|prev| prev != item.rc.top)
            {
                let top = item.rc.top - px(4);
                aa::fill(
                    mem,
                    RECT {
                        left: px(8),
                        top,
                        right: rc.right - px(8),
                        bottom: top + 1,
                    },
                    c.line,
                );
            }
            let hot = item.enabled && popup.hot.get() == Some(item.action);
            let active = item.enabled && item.selected && item.kind != Kind::Switch;
            let ink = if !item.enabled {
                c.muted
            } else if active {
                0xD9FF38
            } else {
                c.text
            };
            let face = aa::inset(item.rc, px(1));
            let cy = (face.top + face.bottom) / 2;
            if !item.title.is_empty() {
                let title = RECT {
                    left: px(12),
                    right: item.rc.left - px(4),
                    ..item.rc
                };
                label(mem, title, item.title, c.dim, DT_LEFT | DT_END_ELLIPSIS);
            }
            if hot || active || matches!(item.kind, Kind::Segment | Kind::Dropdown) {
                let bg = if active {
                    0x232D21
                } else if hot {
                    c.field
                } else {
                    c.low
                };
                let edge = if active {
                    0xD9FF38
                } else if hot {
                    c.accent
                } else {
                    c.line
                };
                aa::rounded(mem, face, px(5), bg, edge);
            }
            let mut text = face;
            let align = match item.kind {
                Kind::Segment => DT_CENTER,
                Kind::Choice => {
                    text.left += px(9);
                    text.right -= px(22);
                    if active {
                        label(
                            mem,
                            RECT {
                                left: text.right,
                                ..face
                            },
                            "✓",
                            ink,
                            DT_CENTER,
                        );
                    }
                    DT_LEFT
                }
                Kind::Dropdown => {
                    text.left += px(6);
                    text.right -= px(18);
                    arrow(mem, face.right - px(9), cy, px(3), ink);
                    DT_LEFT
                }
                Kind::Switch => {
                    let track = RECT {
                        left: face.right - px(38),
                        right: face.right - px(6),
                        top: cy - px(9),
                        bottom: cy + px(9),
                    };
                    let on = item.enabled && item.selected;
                    let color = if on { c.accent } else { c.line };
                    aa::rounded(mem, track, px(9), color, color);
                    let center = if on {
                        track.right - px(9)
                    } else {
                        track.left + px(9)
                    };
                    let knob = RECT {
                        left: center - px(6),
                        right: center + px(6),
                        top: cy - px(6),
                        bottom: cy + px(6),
                    };
                    let fg = if on { c.low } else { c.muted };
                    aa::rounded(mem, knob, px(6), fg, fg);
                    text.left += px(5);
                    text.right = track.left - px(6);
                    DT_LEFT
                }
            };
            label(mem, text, &item.text, ink, align | DT_END_ELLIPSIS);
        }
        let _ = SelectObject(mem, old);
        Ok(())
    });
}
