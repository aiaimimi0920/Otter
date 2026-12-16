//! Double-buffered Direct2D + ClearType painter for PinSettings Tab 3 (`节点`), sharing Scheme B primitives.
#[path = "pin_node_inspector_icons.rs"]
mod icons;
#[path = "pin_node_inspector_text.rs"]
mod text;

use super::{
    button_visual_scheme::{
        d2d_color, draw_toggle_cell, draw_trigger_pill, SIGNAL, SURFACE, TOGGLE_HOT_FG,
        TOGGLE_OFF_FG,
    },
    pin_layer_tree_paint::with_d2d,
    pin_node_inspector_layout::{compute_layout, px, row_rect, HitPart},
    pin_node_inspector_model::{NodeSnapshot, RowControl, TopSlot},
};
use icons::{draw_eye_icon, draw_top_icon};
use text::paint_row_text;
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Gdi::*,
        },
    },
};

const FIELD_BG: u32 = 0x111720;
const FIELD_BORDER: u32 = 0x242a32;
const FIELD_HOT_BORDER: u32 = 0x36414f;
const DIVIDER: u32 = 0x26292c;
const TEXT_MAIN: u32 = 0xf7f8ef;
const TEXT_DISABLED: u32 = 0x555d65;
const SCROLL_THUMB: u32 = 0x43484c;

unsafe fn ui_font(dpi: u32, size: i32) -> HFONT {
    CreateFontW(
        -px(size, dpi),
        0,
        0,
        0,
        FW_NORMAL.0 as i32,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        DEFAULT_PITCH.0 as u32,
        w!("Segoe UI"),
    )
}

pub(in crate::desktop) unsafe fn paint(
    hdc: HDC,
    client: RECT,
    snap: &NodeSnapshot,
    scroll: i32,
    hover: Option<HitPart>,
    pressed: Option<HitPart>,
    editing_row: Option<usize>,
    dpi: u32,
) {
    let w = (client.right - client.left).max(1);
    let h = (client.bottom - client.top).max(1);
    let mem = CreateCompatibleDC(Some(hdc));
    if mem.is_invalid() {
        return;
    }
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    if bmp.is_invalid() {
        let _ = DeleteDC(mem);
        return;
    }
    let old_bmp = SelectObject(mem, bmp.into());
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let layout = compute_layout(local, snap.rows.len(), dpi);
    let s = dpi.max(96) as f32 / 96.0;

    let _ = with_d2d(|rt| {
        if rt.BindDC(mem, &local).is_err() {
            return;
        }
        let Ok(brush) = rt.CreateSolidColorBrush(&d2d_color(TEXT_MAIN, 1.0), None) else {
            return;
        };
        rt.BeginDraw();
        rt.Clear(Some(&d2d_color(SURFACE, 1.0)));

        brush.SetColor(&d2d_color(DIVIDER, 1.0));
        for y_px in [layout.top_divider_y, layout.mid_divider_y] {
            let y = y_px as f32 + 0.5 * s;
            rt.DrawLine(
                D2D_POINT_2F { x: 0.0, y },
                D2D_POINT_2F { x: w as f32, y },
                &brush,
                s,
                None,
            );
        }

        for (i, cell) in snap.top.iter().enumerate() {
            let rc = layout.top_cells[i];
            let f = D2D_RECT_F {
                left: rc.left as f32 + 0.5 * s,
                top: rc.top as f32 + 0.5 * s,
                right: rc.right as f32 - 0.5 * s,
                bottom: rc.bottom as f32 - 0.5 * s,
            };
            let hot = hover == Some(HitPart::Top(cell.slot));
            let down = pressed == Some(HitPart::Top(cell.slot));
            if cell.slot == TopSlot::Run {
                draw_trigger_pill(rt, &brush, f, s, true, hot, down, cell.enabled);
                let dy = if down && cell.enabled { 1.0 * s } else { 0.0 };
                draw_top_icon(
                    rt,
                    &brush,
                    f,
                    s,
                    cell.slot,
                    false,
                    if cell.enabled { SURFACE } else { TEXT_DISABLED },
                    dy,
                );
            } else {
                draw_toggle_cell(rt, &brush, f, s, cell.active, hot, cell.enabled);
                let fg = if cell.active {
                    SIGNAL
                } else if !cell.enabled {
                    TEXT_DISABLED
                } else if hot {
                    TOGGLE_HOT_FG
                } else {
                    TOGGLE_OFF_FG
                };
                draw_top_icon(rt, &brush, f, s, cell.slot, cell.active, fg, 0.0);
            }
        }

        rt.PushAxisAlignedClip(
            &D2D_RECT_F {
                left: 0.0,
                top: layout.list.top as f32,
                right: w as f32,
                bottom: layout.list.bottom as f32,
            },
            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        );

        for (idx, row) in snap.rows.iter().enumerate() {
            let r = row_rect(&layout, idx, scroll);
            if r.bottom <= layout.list.top || r.top >= layout.list.bottom {
                continue;
            }
            let rf = D2D_RECT_F {
                left: r.left as f32 + 0.5 * s,
                top: r.top as f32 + 0.5 * s,
                right: r.right as f32 - 0.5 * s,
                bottom: r.bottom as f32 - 0.5 * s,
            };
            let row_hot = matches!(
                hover,
                Some(HitPart::RowBody(h) | HitPart::RowStepUp(h) | HitPart::RowStepDown(h)) if h == idx
            );
            brush.SetColor(&d2d_color(FIELD_BG, 1.0));
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rf,
                    radiusX: 4.0 * s,
                    radiusY: 4.0 * s,
                },
                &brush,
            );

            if let RowControl::Number {
                range: Some(rng), ..
            } = &row.control
            {
                let fill_w = ((rf.right - rf.left) * rng.ratio()).clamp(0.0, rf.right - rf.left);
                if fill_w > 1.0 {
                    brush.SetColor(&d2d_color(SIGNAL, 0.13));
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                right: rf.left + fill_w,
                                ..rf
                            },
                            radiusX: 3.5 * s,
                            radiusY: 3.5 * s,
                        },
                        &brush,
                    );
                }
            }

            let border_col = if editing_row == Some(idx) {
                SIGNAL
            } else if row_hot {
                FIELD_HOT_BORDER
            } else {
                FIELD_BORDER
            };
            brush.SetColor(&d2d_color(border_col, 1.0));
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rf,
                    radiusX: 4.0 * s,
                    radiusY: 4.0 * s,
                },
                &brush,
                s,
                None,
            );

            let eye_hot = hover == Some(HitPart::RowEye(idx)) && row.eye_enabled;
            let eye_cx = r.left as f32 + layout.eye_w as f32 * 0.52;
            let eye_cy = (r.top + r.bottom) as f32 * 0.5;
            draw_eye_icon(
                rt,
                &brush,
                eye_cx,
                eye_cy,
                s,
                row.eye_visible,
                row.eye_enabled,
                eye_hot,
            );

            match &row.control {
                RowControl::Boolean {
                    checked, enabled, ..
                } => {
                    let sub = D2D_RECT_F {
                        left: rf.right - 38.0 * s,
                        top: rf.top + 2.5 * s,
                        right: rf.right - 2.5 * s,
                        bottom: rf.bottom - 2.5 * s,
                    };
                    draw_toggle_cell(rt, &brush, sub, s, *checked, row_hot, *enabled);
                }
                RowControl::StickerImage { enabled, .. } | RowControl::Trigger { enabled, .. } => {
                    let sub = D2D_RECT_F {
                        left: (rf.left + layout.eye_w as f32 + 34.0 * s).min(rf.right - 46.0 * s),
                        top: rf.top + 2.5 * s,
                        right: rf.right - 2.5 * s,
                        bottom: rf.bottom - 2.5 * s,
                    };
                    let down = pressed == Some(HitPart::RowBody(idx));
                    draw_trigger_pill(rt, &brush, sub, s, false, row_hot, down, *enabled);
                }
                _ => {}
            }
        }

        let list_h = (layout.list.bottom - layout.list.top).max(1);
        let content_h = (snap.rows.len() as i32) * layout.row_stride;
        if content_h > list_h {
            let thumb_h = ((list_h as f32 / content_h as f32) * list_h as f32)
                .round()
                .max(16.0 * s) as i32;
            let max_scroll = (content_h - list_h).max(1);
            let thumb_y = layout.scroll_track.top
                + (((scroll.clamp(0, max_scroll) as f32) / (max_scroll as f32))
                    * ((list_h - thumb_h).max(0) as f32))
                    .round() as i32;
            brush.SetColor(&d2d_color(SCROLL_THUMB, 0.92));
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: layout.scroll_track.left as f32,
                        top: thumb_y as f32,
                        right: layout.scroll_track.right as f32,
                        bottom: (thumb_y + thumb_h) as f32,
                    },
                    radiusX: 1.5 * s,
                    radiusY: 1.5 * s,
                },
                &brush,
            );
        }

        rt.PopAxisAlignedClip();
        let _ = rt.EndDraw(None, None);
    });
    let _ = GdiFlush();

    let font = ui_font(dpi, 11);
    let old_font = SelectObject(mem, font.into());
    SetBkMode(mem, TRANSPARENT);
    let clip = CreateRectRgn(
        layout.list.left,
        layout.list.top,
        layout.list.right,
        layout.list.bottom,
    );
    let _ = SelectClipRgn(mem, Some(clip));

    for (idx, row) in snap.rows.iter().enumerate() {
        let r = row_rect(&layout, idx, scroll);
        if r.bottom <= layout.list.top || r.top >= layout.list.bottom {
            continue;
        }
        paint_row_text(
            mem,
            &layout,
            idx,
            r,
            row,
            hover,
            editing_row == Some(idx),
            dpi,
        );
    }

    let _ = SelectClipRgn(mem, None);
    let _ = DeleteObject(clip.into());
    let _ = SelectObject(mem, old_font);
    let _ = DeleteObject(font.into());
    let _ = BitBlt(hdc, client.left, client.top, w, h, Some(mem), 0, 0, SRCCOPY);
    let _ = SelectObject(mem, old_bmp);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
}
