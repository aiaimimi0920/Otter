//! PinSettings Tab 3 (`节点`): the D2D controls, ClearType text and live EDIT share the same roles.
#[path = "pin_node_inspector_icons.rs"]
mod icons;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "pin_node_inspector_tests.rs"]
mod tests;
#[path = "pin_node_inspector_text.rs"]
mod text;

use super::{
    button_visual_scheme::{active_face, d2d_color},
    chrome_skin as skin,
    pin_layer_tree_paint::{gdi_rgb, with_d2d},
    pin_node_inspector_layout::{compute_layout, px, row_rect, trigger_layout, HitPart},
    pin_node_inspector_model::{NodeSnapshot, RowControl, TopSlot},
};
use crate::win_prelude::gdi::*;
use icons::{draw_eye_icon, draw_top_icon};
use neuro_mini_ui::theme::Interaction;
use text::paint_row_text;
use windows::core::w;
#[cfg(test)]
use windows::Win32::Foundation::POINT;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;

pub(super) fn field_rgb() -> u32 {
    skin::field()
}

pub(super) fn text_rgb() -> u32 {
    skin::text()
}

enum Key {
    Toggle(bool),
    Trigger,
    Run,
}

/// Use the tab face itself as the latched indicator. Reserve capsules for one-shot actions.
unsafe fn draw_key(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    rect: D2D_RECT_F,
    s: f32,
    key: Key,
    state: Interaction,
) -> u32 {
    let (fill, ink, edge) = if matches!(key, Key::Toggle(true)) && state != Interaction::Disabled {
        active_face()
    } else {
        let role = if matches!(key, Key::Run) {
            skin::Command::Primary
        } else {
            skin::Command::Standard
        };
        let style = skin::command(role, state, false);
        (style.fill, style.ink, style.edge)
    };
    let radius = if matches!(key, Key::Toggle(_)) {
        4.0 * s
    } else {
        (rect.bottom - rect.top) * 0.5
    };
    let shape = D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    };
    brush.SetColor(&d2d_color(fill, 1.0));
    rt.FillRoundedRectangle(&shape, brush);
    brush.SetColor(&d2d_color(edge, 1.0));
    rt.DrawRoundedRectangle(&shape, brush, s, None);
    ink
}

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

    let surface = skin::panel();
    let mut drawn = false;
    with_d2d(|rt| {
        if rt.BindDC(mem, &local).is_err() {
            return;
        }
        let Ok(brush) = rt.CreateSolidColorBrush(&d2d_color(text_rgb(), 1.0), None) else {
            return;
        };
        rt.BeginDraw();
        rt.Clear(Some(&d2d_color(surface, 1.0)));

        brush.SetColor(&d2d_color(skin::line(), 1.0));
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
            let run = cell.slot == TopSlot::Run;
            let key = if run {
                Key::Run
            } else {
                Key::Toggle(cell.active)
            };
            let state = skin::interaction(cell.enabled, hot, down);
            let fg = draw_key(rt, &brush, f, s, key, state);
            let dy = if down && cell.enabled { s } else { 0.0 };
            draw_top_icon(rt, &brush, f, s, cell.slot, cell.active, fg, dy);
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
            brush.SetColor(&d2d_color(field_rgb(), 1.0));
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
                    brush.SetColor(&d2d_color(skin::accent(), 0.13));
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
                skin::accent()
            } else if row_hot {
                skin::dim()
            } else {
                skin::edge()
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
                    let down = pressed == Some(HitPart::RowBody(idx));
                    draw_key(
                        rt,
                        &brush,
                        sub,
                        s,
                        Key::Toggle(*checked),
                        skin::interaction(*enabled, row_hot, down),
                    );
                }
                RowControl::StickerImage { enabled, .. } | RowControl::Trigger { enabled, .. } => {
                    let trigger = trigger_layout(&layout, r, &row.control, dpi);
                    let sub = D2D_RECT_F {
                        left: trigger.button.left as f32,
                        top: trigger.button.top as f32,
                        right: trigger.button.right as f32,
                        bottom: trigger.button.bottom as f32,
                    };
                    let down = pressed == Some(HitPart::RowBody(idx));
                    draw_key(
                        rt,
                        &brush,
                        sub,
                        s,
                        Key::Trigger,
                        skin::interaction(*enabled, row_hot, down),
                    );
                    if let Some((chip, rgb)) = trigger.swatch {
                        let shape = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: chip.left as f32,
                                top: chip.top as f32,
                                right: chip.right as f32,
                                bottom: chip.bottom as f32,
                            },
                            radiusX: 2.5 * s,
                            radiusY: 2.5 * s,
                        };
                        brush.SetColor(&d2d_color(rgb, 1.0));
                        rt.FillRoundedRectangle(&shape, &brush);
                        brush.SetColor(&d2d_color(skin::edge(), 1.0));
                        rt.DrawRoundedRectangle(&shape, &brush, s, None);
                    }
                }
                _ => {}
            }
        }

        if let Some((_, thumb, _, _)) = super::pin_node_inspector_layout::scrollbar_metrics(
            &layout,
            snap.rows.len(),
            scroll,
            dpi,
        ) {
            brush.SetColor(&d2d_color(skin::scroll(), 0.92));
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: thumb.left as f32,
                        top: thumb.top as f32,
                        right: thumb.right as f32,
                        bottom: thumb.bottom as f32,
                    },
                    radiusX: 1.5 * s,
                    radiusY: 1.5 * s,
                },
                &brush,
            );
        }

        rt.PopAxisAlignedClip();
        drawn = rt.EndDraw(None, None).is_ok();
    });
    if !drawn {
        SetDCBrushColor(mem, gdi_rgb(surface));
        FillRect(mem, &local, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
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
