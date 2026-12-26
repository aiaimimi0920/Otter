//! Double-buffered 100% solid opaque Direct2D + ClearType painter for the Alt+E Bottom AI Panel.
#[path = "pin_ai_panel_icons.rs"]
mod icons;

use super::{
    model::{AiTask, TaskStatus},
    panel_layout::{HitPart, PanelLayout, PrimarySlot, RowRects, ToggleKind},
    target::dip_px,
};
use crate::{
    desktop::{
        button_visual_scheme::{
            d2d_color, draw_toggle_cell, draw_trigger_pill, SIGNAL, SURFACE, TOGGLE_HOT_FG,
            TOGGLE_OFF_FG,
        },
        pin_layer_tree_paint::{gdi_rgb, with_d2d},
    },
    ui_text::text as tr,
};
use icons::{draw_primary_icon, draw_toggle_icon};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::Common::*, Direct2D::*, Gdi::*},
    },
};

pub(in crate::desktop) const PANEL_BG: u32 = SURFACE;
const PANEL_BORDER: u32 = 0x26292d;
const DIVIDER_COLOR: u32 = 0x1c222b;
const ROW_BG: u32 = 0x0e131b;
const ROW_EDIT_BG: u32 = 0x181e29;
const ROW_BORDER: u32 = 0x1e2734;
const TEXT_MAIN: u32 = 0xe6eef8;
const TEXT_MUTED: u32 = 0x7c8b9e;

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

    let bg_brush = CreateSolidBrush(gdi_rgb(PANEL_BG));
    FillRect(mem, &client, bg_brush);
    let _ = DeleteObject(bg_brush.into());

    let visible_tasks = if state.tasks.is_empty() {
        &[][..]
    } else {
        let start = state.scroll_index.min(layout.max_scroll);
        &state.tasks[start..(start + layout.rows.len()).min(state.tasks.len())]
    };

    let _ = with_d2d(|rt| {
        if rt.BindDC(mem, &client).is_ok() {
            rt.BeginDraw();
            if let Ok(brush) = rt.CreateSolidColorBrush(&d2d_color(PANEL_BORDER, 1.0), None) {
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
                    draw_toggle_cell(rt, &brush, to_d2d(rc), s, active, hot, true);
                    let fg = if active {
                        SIGNAL
                    } else if hot {
                        TOGGLE_HOT_FG
                    } else {
                        TOGGLE_OFF_FG
                    };
                    draw_toggle_icon(rt, &brush, kind, rc, fg, active, hot, s);
                }

                if let Some(div_x) = layout.top_divider_x {
                    let x = div_x as f32 + 0.5;
                    brush.SetColor(&d2d_color(PANEL_BORDER, 1.0));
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
                    draw_trigger_pill(rt, &brush, to_d2d(prc), s, true, hot, pressed, enabled);
                    let fg = if enabled { SURFACE } else { 0x6b7788 };
                    draw_primary_icon(rt, &brush, state.slot, prc, fg, s);
                }

                if let Some(div_y) = layout.divider_y {
                    let pad = dip_px(6, dpi) as f32;
                    brush.SetColor(&d2d_color(DIVIDER_COLOR, 1.0));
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
            draw_text_line(mem, tr("pin-ai-mask-send"), rc, 0x9fb1c7, DT_CENTER);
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

unsafe fn paint_task_row_shapes(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: &RowRects,
    task: &AiTask,
    state: &PaintState<'_>,
    s: f32,
) {
    let is_editing = state.editing_id == Some(task.id) || task.status == TaskStatus::Editing;
    let rejected =
        matches!(task.status, TaskStatus::Review { approved: false }) && !state.extra_expand;
    let (bg, border, rad) = if is_editing {
        (ROW_EDIT_BG, 0x9ec628, 9.0 * s)
    } else if rejected {
        (0x131116, 0x382328, 5.0 * s)
    } else {
        (ROW_BG, ROW_BORDER, 5.0 * s)
    };
    draw_round_box(rt, brush, r.row, rad, bg, border, s);

    let whole = task.target.is_whole_pin();
    let loc_hot = state.hover == Some(HitPart::TaskLocate(task.id));
    let (p_bg, p_bd) = if whole {
        (0x172622, if loc_hot { SIGNAL } else { 0x357a6e })
    } else {
        (0x1b2434, if loc_hot { SIGNAL } else { 0x2f3e54 })
    };
    draw_round_box(rt, brush, r.locate, 3.5 * s, p_bg, p_bd, s);

    if let Some(circle) = r.commit_circle {
        let cx = (circle.left + circle.right) as f32 * 0.5;
        let cy = (circle.top + circle.bottom) as f32 * 0.5;
        let cr = (circle.right - circle.left) as f32 * 0.5;
        let c_bg = if state.editing_has_text {
            0xe5edf8
        } else {
            0x252e3d
        };
        brush.SetColor(&d2d_color(c_bg, 1.0));
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: cr,
                radiusY: cr,
            },
            brush,
        );
        let fg = if state.editing_has_text {
            0x0b1017
        } else {
            0x637286
        };
        brush.SetColor(&d2d_color(fg, 1.0));
        let aw = 3.8 * s;
        rt.DrawLine(
            D2D_POINT_2F { x: cx - aw, y: cy },
            D2D_POINT_2F { x: cx + aw, y: cy },
            brush,
            1.6 * s,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx + 0.5 * s,
                y: cy - 3.0 * s,
            },
            D2D_POINT_2F { x: cx + aw, y: cy },
            brush,
            1.6 * s,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx + 0.5 * s,
                y: cy + 3.0 * s,
            },
            D2D_POINT_2F { x: cx + aw, y: cy },
            brush,
            1.6 * s,
            None,
        );
    } else if let (Some(yes), Some(no)) = (r.approve_yes, r.approve_no) {
        draw_round_box(rt, brush, r.status_area, 4.0 * s, 0x0a0e14, 0x253142, s);
        if task.is_approved() {
            draw_round_box(rt, brush, yes, 3.0 * s, 0x1b2714, 0x82a820, s);
        } else {
            draw_round_box(rt, brush, no, 3.0 * s, 0x2b171a, 0x8c3b44, s);
        }
    } else {
        let (s_bg, s_bd) = match task.status {
            TaskStatus::Running => (0x10202b, 0x2d6c88),
            TaskStatus::DoneExpanded | TaskStatus::Review { .. } => (0x182413, 0x6c8c1c),
            TaskStatus::Failed => (0x2a1518, 0x8c3b44),
            _ => (0x18202c, 0x334258),
        };
        draw_round_box(rt, brush, r.status_area, 3.5 * s, s_bg, s_bd, s);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn paint_task_row_text(
    hdc: HDC,
    r: &RowRects,
    task: &AiTask,
    state: &PaintState<'_>,
    font_norm: HFONT,
    font_bold: HFONT,
    font_strike: HFONT,
    dpi: u32,
) {
    let mut loc_rc = r.locate;
    loc_rc.left += dip_px(4, dpi);
    loc_rc.right -= dip_px(4, dpi);
    let loc_fg = if task.target.is_whole_pin() {
        0x7ef7d4
    } else {
        0xdce6f4
    };
    draw_text_line(
        hdc,
        &task.target.label(),
        loc_rc,
        loc_fg,
        DT_CENTER | DT_END_ELLIPSIS,
    );

    let is_editing = state.editing_id == Some(task.id) || task.status == TaskStatus::Editing;
    if !is_editing {
        let rejected =
            matches!(task.status, TaskStatus::Review { approved: false }) && !state.extra_expand;
        let display = task.summary_prompt();
        if rejected {
            let _ = SelectObject(hdc, font_strike.into());
            draw_text_line(hdc, &display, r.prompt, 0x788394, DT_LEFT | DT_END_ELLIPSIS);
            let _ = SelectObject(hdc, font_norm.into());
        } else {
            draw_text_line(
                hdc,
                &display,
                r.prompt,
                TEXT_MAIN,
                DT_LEFT | DT_END_ELLIPSIS,
            );
        }
    }

    if let (Some(yes), Some(no)) = (r.approve_yes, r.approve_no) {
        let approved = task.is_approved();
        let _ = SelectObject(hdc, if approved { font_bold } else { font_norm }.into());
        draw_text_line(
            hdc,
            tr("pin-ai-approve-yes"),
            yes,
            if approved { SIGNAL } else { TEXT_MUTED },
            DT_CENTER,
        );
        let _ = SelectObject(hdc, if !approved { font_bold } else { font_norm }.into());
        draw_text_line(
            hdc,
            tr("pin-ai-approve-no"),
            no,
            if !approved { 0xff9494 } else { TEXT_MUTED },
            DT_CENTER,
        );
        let _ = SelectObject(hdc, font_norm.into());
    } else if r.commit_circle.is_none() {
        let (txt, fg) = match task.status {
            TaskStatus::Running => (tr("pin-ai-status-running"), 0x7be8ff),
            TaskStatus::DoneExpanded | TaskStatus::Review { .. } => {
                (tr("pin-ai-status-expanded"), SIGNAL)
            }
            TaskStatus::Failed => (tr("pin-ai-status-failed"), 0xff9494),
            _ => (tr("pin-ai-status-queued"), 0xb8c5d6),
        };
        draw_text_line(hdc, txt, r.status_area, fg, DT_CENTER | DT_END_ELLIPSIS);
    }

    let del_hot = state.hover == Some(HitPart::TaskDelete(task.id));
    draw_text_line(
        hdc,
        "✕",
        r.delete,
        if del_hot { 0xffffff } else { 0x6f7e91 },
        DT_CENTER,
    );
}
