//! ClearType single-row text and micro-stepper glyph rendering for PinSettings Tab 3 (`节点`).
use crate::desktop::{
    button_visual_scheme::{SIGNAL, TOGGLE_OFF_FG, TRIGGER_FG},
    pin_node_inspector_layout::{px, HitPart, Layout},
    pin_node_inspector_model::{NodeRow, RowControl},
};
use windows::Win32::{
    Foundation::{COLORREF, RECT},
    Graphics::Gdi::*,
};

const TEXT_MAIN: u32 = 0xf7f8ef;
const TEXT_MUTED: u32 = 0x929a9f;
const TEXT_DISABLED: u32 = 0x555d65;
const PORT_BADGE: u32 = 0xc084fc;

const fn gdi_rgb(hex: u32) -> COLORREF {
    COLORREF(((hex & 0xff) << 16) | (hex & 0xff00) | ((hex >> 16) & 0xff))
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn paint_row_text(
    dc: HDC,
    layout: &Layout,
    idx: usize,
    r: RECT,
    row: &NodeRow,
    hover: Option<HitPart>,
    editing: bool,
    dpi: u32,
) {
    let draw_str = |text: &str, mut rc: RECT, color: u32, flags: DRAW_TEXT_FORMAT| {
        if rc.right <= rc.left || text.is_empty() {
            return;
        }
        SetTextColor(dc, gdi_rgb(color));
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let _ = DrawTextW(
            dc,
            &mut wide,
            &mut rc,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS | flags,
        );
    };

    let lbl_left = r.left + layout.eye_w + px(1, dpi);
    let linked = matches!(
        row.control,
        RowControl::Number { linked: true, .. } | RowControl::Text { linked: true, .. }
    );
    let lbl_color = if linked { PORT_BADGE } else { TEXT_MUTED };

    match &row.control {
        RowControl::Port { output } => {
            let badge = crate::ui_text::text(if *output {
                "pin-node-port-out"
            } else {
                "pin-node-port-in"
            });
            let bw = px(20, dpi);
            draw_str(
                &row.label,
                RECT {
                    left: lbl_left,
                    right: r.right - bw,
                    ..r
                },
                TEXT_MUTED,
                DT_LEFT,
            );
            draw_str(
                badge,
                RECT {
                    left: r.right - bw,
                    right: r.right - px(4, dpi),
                    ..r
                },
                PORT_BADGE,
                DT_RIGHT,
            );
        }
        RowControl::Boolean {
            checked, enabled, ..
        } => {
            draw_str(
                &row.label,
                RECT {
                    left: lbl_left,
                    right: r.right - px(41, dpi),
                    ..r
                },
                lbl_color,
                DT_LEFT,
            );
            let txt = crate::ui_text::text(if *checked {
                "pin-node-bool-on"
            } else {
                "pin-node-bool-off"
            });
            let fg = if *checked {
                SIGNAL
            } else if *enabled {
                TOGGLE_OFF_FG
            } else {
                TEXT_DISABLED
            };
            draw_str(
                txt,
                RECT {
                    left: r.right - px(38, dpi),
                    right: r.right - px(6, dpi),
                    ..r
                },
                fg,
                DT_CENTER,
            );
        }
        RowControl::StickerImage { text, enabled, .. }
        | RowControl::Trigger { text, enabled, .. } => {
            let pill_left = (r.left + layout.eye_w + px(34, dpi)).min(r.right - px(46, dpi));
            draw_str(
                &row.label,
                RECT {
                    left: lbl_left,
                    right: pill_left - px(2, dpi),
                    ..r
                },
                lbl_color,
                DT_LEFT,
            );
            draw_str(
                text,
                RECT {
                    left: pill_left + px(4, dpi),
                    right: r.right - px(5, dpi),
                    ..r
                },
                if *enabled { TRIGGER_FG } else { TEXT_DISABLED },
                DT_CENTER,
            );
        }
        RowControl::Select {
            current, enabled, ..
        } => {
            let split = lbl_left + ((r.right - lbl_left) * 42 / 100).max(px(26, dpi));
            draw_str(
                &row.label,
                RECT {
                    left: lbl_left,
                    right: split,
                    ..r
                },
                lbl_color,
                DT_LEFT,
            );
            draw_str(
                current,
                RECT {
                    left: split + px(2, dpi),
                    right: r.right - px(13, dpi),
                    ..r
                },
                if *enabled { TEXT_MAIN } else { TEXT_DISABLED },
                DT_RIGHT,
            );
            draw_str(
                "▾",
                RECT {
                    left: r.right - px(13, dpi),
                    right: r.right - px(2, dpi),
                    ..r
                },
                TEXT_MUTED,
                DT_CENTER,
            );
        }
        RowControl::Number { text, enabled, .. } => {
            let split = lbl_left + ((r.right - lbl_left) * 42 / 100).max(px(26, dpi));
            draw_str(
                &row.label,
                RECT {
                    left: lbl_left,
                    right: split,
                    ..r
                },
                lbl_color,
                DT_LEFT,
            );
            if !editing {
                draw_str(
                    text,
                    RECT {
                        left: split + px(2, dpi),
                        right: r.right - layout.step_w - px(1, dpi),
                        ..r
                    },
                    if *enabled { TEXT_MAIN } else { TEXT_DISABLED },
                    DT_RIGHT,
                );
                let mid = (r.top + r.bottom) / 2;
                let up_col = if hover == Some(HitPart::RowStepUp(idx)) && *enabled {
                    SIGNAL
                } else {
                    TEXT_MUTED
                };
                let dn_col = if hover == Some(HitPart::RowStepDown(idx)) && *enabled {
                    SIGNAL
                } else {
                    TEXT_MUTED
                };
                draw_str(
                    "▴",
                    RECT {
                        left: r.right - layout.step_w,
                        top: r.top,
                        right: r.right - px(1, dpi),
                        bottom: mid + px(1, dpi),
                    },
                    up_col,
                    DT_CENTER,
                );
                draw_str(
                    "▾",
                    RECT {
                        left: r.right - layout.step_w,
                        top: mid - px(1, dpi),
                        right: r.right - px(1, dpi),
                        bottom: r.bottom,
                    },
                    dn_col,
                    DT_CENTER,
                );
            }
        }
        RowControl::Text { text, enabled, .. } => {
            let split = lbl_left + ((r.right - lbl_left) * 38 / 100).max(px(24, dpi));
            draw_str(
                &row.label,
                RECT {
                    left: lbl_left,
                    right: split,
                    ..r
                },
                lbl_color,
                DT_LEFT,
            );
            if !editing {
                draw_str(
                    text,
                    RECT {
                        left: split + px(2, dpi),
                        right: r.right - px(4, dpi),
                        ..r
                    },
                    if *enabled { TEXT_MAIN } else { TEXT_DISABLED },
                    DT_RIGHT,
                );
            }
        }
    }
}
