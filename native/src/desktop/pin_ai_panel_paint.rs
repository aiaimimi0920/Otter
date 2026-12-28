//! Double-buffered 100% solid opaque Direct2D + ClearType painter for the Alt+E Bottom AI Panel.
#[path = "pin_ai_panel_icons.rs"]
mod icons;

use crate::desktop::chrome_skin as skin;
#[path = "pin_ai_panel_rows.rs"]
mod rows;
use super::{
    model::{AiTask, TaskStatus},
    panel_layout::{HitPart, PanelLayout, PrimarySlot, RowRects, ToggleKind},
    target::dip_px,
};
use crate::{
    desktop::{
        button_visual_scheme::d2d_color,
        pin_layer_tree_paint::{gdi_rgb, with_d2d},
    },
    ui_text::text as tr,
};
use icons::{draw_primary_icon, draw_toggle_icon};
use rows::{paint_task_row_shapes, paint_task_row_text};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::Common::*, Direct2D::*, Gdi::*},
    },
};

pub(in crate::desktop) struct PaintState<'a> {
    pub mask_hint: bool,
    pub auto_hint: bool,
    pub editor_on_pin: bool,
    pub polish_enabled: bool,
    pub batch_mode: bool,
    pub extra_expand: bool,
    pub slot: PrimarySlot,
    pub tasks: &'a [AiTask],
    pub scroll_index: usize,
    pub editing_id: Option<u64>,
    pub editing_has_text: bool,
    pub hover: Option<HitPart>,
    pub pressed: Option<HitPart>,
}

fn to_d2d(r: RECT) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left as f32,
        top: r.top as f32,
        right: r.right as f32,
        bottom: r.bottom as f32,
    }
}

unsafe fn make_font(dpi: u32, size_dip: i32, bold: bool, strikeout: bool) -> HFONT {
    CreateFontW(
        -dip_px(size_dip, dpi),
        0,
        0,
        0,
        if bold { FW_SEMIBOLD.0 } else { FW_NORMAL.0 } as i32,
        0,
        0,
        u32::from(strikeout),
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        DEFAULT_PITCH.0 as u32,
        w!("Segoe UI"),
    )
}

unsafe fn draw_text_line(hdc: HDC, text: &str, mut rc: RECT, color: u32, flags: DRAW_TEXT_FORMAT) {
    SetTextColor(hdc, gdi_rgb(color));
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let _ = DrawTextW(
        hdc,
        &mut wide,
        &mut rc,
        flags | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
}

pub(in crate::desktop) unsafe fn paint_panel(
    hdc: HDC,
    client: RECT,
    layout: &PanelLayout,
    state: &PaintState<'_>,
    dpi: u32,
) -> bool {
    let w = (client.right - client.left).max(1);
    let h = (client.bottom - client.top).max(1);
    let s = dpi as f32 / 96.0;

    let mem = CreateCompatibleDC(Some(hdc));
    if mem.is_invalid() {
        return false;
    }
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem, bmp.into());

    SetDCBrushColor(mem, gdi_rgb(skin::panel()));
    FillRect(mem, &client, HBRUSH(GetStockObject(DC_BRUSH).0));

    let visible_tasks = if state.tasks.is_empty() {
        &[][..]
    } else {
        let start = state.scroll_index.min(layout.max_scroll);
        &state.tasks[start..(start + layout.rows.len()).min(state.tasks.len())]
    };

    let _ = with_d2d(|rt| {
        if rt.BindDC(mem, &client).is_ok() {
            rt.BeginDraw();
            if let Ok(brush) = rt.CreateSolidColorBrush(&d2d_color(skin::edge(), 1.0), None) {
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 0.5,
                            top: 0.5,
                            right: w as f32 - 0.5,
                            bottom: h as f32 - 0.5,
                        },
                        radiusX: 9.0 * s,
                        radiusY: 9.0 * s,
                    },
                    &brush,
                    1.0 * s,
                    None,
                );

                for &(kind, rc) in &layout.toggles {
                    let active = match kind {
                        ToggleKind::AutoHint => state.auto_hint,
                        ToggleKind::EditorOnPin => state.editor_on_pin,
                        ToggleKind::FlowPolish => state.polish_enabled,
                        ToggleKind::BatchMode => state.batch_mode,
                        ToggleKind::ExtraExpand => state.extra_expand,
                    };
                    let hot = state.hover == Some(HitPart::Toggle(kind));
                    let fg = {
                        let face = skin::face(
                            neuro_mini_ui::theme::Face::Segment { selected: active },
                            true,
                            hot,
                            false,
                            false,
                        );
                        draw_round_box(rt, &brush, rc, 4.0 * s, face.fill, face.edge, s);
                        face.ink
                    };
                    draw_toggle_icon(rt, &brush, kind, rc, fg, active, hot, s);
                }

                if let Some(div_x) = layout.top_divider_x {
                    let x = div_x as f32 + 0.5;
                    brush.SetColor(&d2d_color(skin::edge(), 1.0));
                    rt.DrawLine(
                        D2D_POINT_2F { x, y: 13.0 * s },
                        D2D_POINT_2F { x, y: 25.0 * s },
                        &brush,
                        1.0 * s,
                        None,
                    );
                }
                if let Some(prc) = layout.primary {
                    let enabled = match state.slot {
                        PrimarySlot::ApplyAll => true,
                        PrimarySlot::SendAll { queued } => queued > 0,
                        PrimarySlot::Hidden => false,
                    };
                    let hot = state.hover == Some(HitPart::Primary);
                    let pressed = state.pressed == Some(HitPart::Primary);
                    let fg = {
                        let face = skin::face(
                            neuro_mini_ui::theme::Face::Primary,
                            enabled,
                            hot,
                            pressed,
                            false,
                        );
                        draw_round_box(
                            rt,
                            &brush,
                            prc,
                            (prc.bottom - prc.top) as f32 / 2.0,
                            face.fill,
                            face.edge,
                            s,
                        );
                        face.ink
                    };
                    draw_primary_icon(rt, &brush, state.slot, prc, fg, s);
                }

                if let Some(div_y) = layout.divider_y {
                    let pad = dip_px(6, dpi) as f32;
                    brush.SetColor(&d2d_color(skin::line(), 1.0));
                    rt.DrawLine(
                        D2D_POINT_2F {
                            x: pad,
                            y: div_y as f32,
                        },
                        D2D_POINT_2F {
                            x: w as f32 - pad,
                            y: div_y as f32,
                        },
                        &brush,
                        1.0,
                        None,
                    );
                }

                for (row_rc, task) in layout.rows.iter().zip(visible_tasks.iter()) {
                    paint_task_row_shapes(rt, &brush, row_rc, task, state, s);
                }
            }
            let _ = rt.EndDraw(None, None);
        }
    });

    if !visible_tasks.is_empty() {
        SetBkMode(mem, TRANSPARENT);
        let font_norm = make_font(dpi, 12, false, false);
        let font_bold = make_font(dpi, 12, true, false);
        let font_strike = make_font(dpi, 12, false, true);
        let old_font = SelectObject(mem, font_norm.into());
        if state.mask_hint {
            let rc = RECT {
                left: dip_px(186, dpi),
                right: w - dip_px(4, dpi),
                top: dip_px(7, dpi),
                bottom: dip_px(31, dpi),
            };
            draw_text_line(mem, tr("pin-ai-mask-send"), rc, skin::muted(), DT_CENTER);
        }
        for (row_rc, task) in layout.rows.iter().zip(visible_tasks.iter()) {
            paint_task_row_text(
                mem,
                row_rc,
                task,
                state,
                font_norm,
                font_bold,
                font_strike,
                dpi,
            );
        }

        let _ = SelectObject(mem, old_font);
        let _ = DeleteObject(font_norm.into());
        let _ = DeleteObject(font_bold.into());
        let _ = DeleteObject(font_strike.into());
    }

    let painted = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY).is_ok();
    let _ = SelectObject(mem, old_bmp);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    painted && state.mask_hint && !visible_tasks.is_empty()
}

unsafe fn draw_round_box(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    rc: RECT,
    rad: f32,
    fill: u32,
    border: u32,
    s: f32,
) {
    let rr = D2D1_ROUNDED_RECT {
        rect: to_d2d(rc),
        radiusX: rad,
        radiusY: rad,
    };
    brush.SetColor(&d2d_color(fill, 1.0));
    rt.FillRoundedRectangle(&rr, brush);
    brush.SetColor(&d2d_color(border, 1.0));
    rt.DrawRoundedRectangle(&rr, brush, 1.0 * s, None);
}
