//! ClearType single-row text and micro-stepper glyph rendering for PinSettings Tab 3 (`节点`).
use super::{active_face, skin, text_rgb};
use crate::desktop::{
    pin_layer_tree_paint::gdi_rgb,
    pin_node_inspector_layout::{px, trigger_layout, value_split, HitPart, Layout},
    pin_node_inspector_model::{NodeRow, RowControl},
    strip_theme,
};
use neuro_mini_ui::theme::Graphite;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    DrawTextW, SetTextColor, DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HDC,
};

// Preserve the port hue but use a darker ink against a light field.
fn port_badge() -> u32 {
    match strip_theme::current() {
        Graphite::Light => 0x7e22ce,
        Graphite::Dark => 0xc084fc,
    }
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
    let muted = skin::muted();
    let disabled = skin::disabled();
    let accent = skin::accent();
    let lbl_color = if linked { port_badge() } else { muted };

    match &row.control {
        RowControl::Port { output } => {
            let badge = crate::ui_text::text(if *output {
                "pin-node-port-out"
            } else {
                "pin-node-port-in"
            });
            let bw = px(28, dpi);
            draw_str(
                &row.label,
                RECT {
                    left: lbl_left,
                    right: r.right - bw,
                    ..r
                },
                muted,
                DT_LEFT,
            );
            draw_str(
                badge,
                RECT {
                    left: r.right - bw,
                    right: r.right - px(4, dpi),
                    ..r
                },
                port_badge(),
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
            let fg = if !*enabled {
                disabled
            } else if *checked {
                active_face().1
            } else {
                skin::muted()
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
            let trigger = trigger_layout(layout, r, &row.control, dpi);
            draw_str(&row.label, trigger.label, lbl_color, DT_LEFT);
            draw_str(
                text,
                trigger.value,
                if *enabled { skin::text() } else { disabled },
                DT_CENTER,
            );
        }
        RowControl::Select {
            current, enabled, ..
        } => {
            let split = value_split(layout, r, dpi);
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
                if *enabled { text_rgb() } else { disabled },
                DT_RIGHT,
            );
            draw_str(
                "▾",
                RECT {
                    left: r.right - px(13, dpi),
                    right: r.right - px(2, dpi),
                    ..r
                },
                muted,
                DT_CENTER,
            );
        }
        RowControl::Number { text, enabled, .. } => {
            let split = value_split(layout, r, dpi);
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
                    if *enabled { text_rgb() } else { disabled },
                    DT_RIGHT,
                );
                let mid = (r.top + r.bottom) / 2;
                let up_col = if hover == Some(HitPart::RowStepUp(idx)) && *enabled {
                    accent
                } else {
                    muted
                };
                let dn_col = if hover == Some(HitPart::RowStepDown(idx)) && *enabled {
                    accent
                } else {
                    muted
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
                    if *enabled { text_rgb() } else { disabled },
                    DT_RIGHT,
                );
            }
        }
    }
}
