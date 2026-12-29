//! Task rows retain their status, target and approval semantics; colors are chrome only.
use super::*;
use icons::Glyph;

unsafe fn action(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    state: &PaintState<'_>,
    part: HitPart,
    rect: RECT,
    glyph: Glyph,
    s: f32,
) {
    let hot = state.hover == Some(part);
    let down = state.pressed == Some(part);
    let destructive = matches!(part, HitPart::TaskDelete(_));
    if hot || down {
        let fill = if down { skin::down() } else { skin::hot() };
        draw_round_box(rt, brush, rect, 4.0 * s, fill, skin::edge(), s);
    }
    let ink = if destructive && hot {
        skin::danger()
    } else if hot {
        skin::text()
    } else {
        skin::muted()
    };
    icons::draw(rt, brush, glyph, rect, ink, s * 0.82);
}

pub(super) unsafe fn paint_task_row_shapes(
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
        (skin::field(), skin::accent(), 9.0 * s)
    } else if rejected || task.status == TaskStatus::Failed {
        (skin::low(), skin::danger(), 5.0 * s)
    } else {
        (skin::low(), skin::line(), 5.0 * s)
    };
    draw_round_box(rt, brush, r.row, rad, bg, border, s);

    let whole = task.target.is_whole_pin();
    let loc_hot = state.hover == Some(HitPart::TaskLocate(task.id));
    let (p_bg, p_bd) = if whole {
        (
            skin::control(),
            if loc_hot {
                skin::accent()
            } else {
                skin::success()
            },
        )
    } else {
        (
            skin::control(),
            if loc_hot {
                skin::accent()
            } else {
                skin::edge()
            },
        )
    };
    draw_round_box(rt, brush, r.locate, 3.5 * s, p_bg, p_bd, s);
    if let Some(retry) = r.retry {
        action(
            rt,
            brush,
            state,
            HitPart::TaskRetry(task.id),
            retry,
            Glyph::Retry,
            s,
        );
    }
    if let Some(edit) = r.reedit {
        action(
            rt,
            brush,
            state,
            HitPart::TaskPrompt(task.id),
            edit,
            Glyph::Edit,
            s,
        );
    }
    let remove = if task.status == TaskStatus::Running {
        Glyph::Cancel
    } else {
        Glyph::Remove
    };
    action(
        rt,
        brush,
        state,
        HitPart::TaskDelete(task.id),
        r.delete,
        remove,
        s,
    );

    if let Some(circle) = r.commit_circle {
        let cx = (circle.left + circle.right) as f32 * 0.5;
        let cy = (circle.top + circle.bottom) as f32 * 0.5;
        let cr = (circle.right - circle.left) as f32 * 0.5;
        let c_bg = if state.editing_has_text {
            skin::switch_on()
        } else {
            skin::control()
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
            skin::thumb_on()
        } else {
            skin::disabled()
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
        draw_round_box(
            rt,
            brush,
            r.status_area,
            4.0 * s,
            skin::low(),
            skin::edge(),
            s,
        );
        for (value, rect) in [(true, yes), (false, no)] {
            let selected = task.is_approved() == value;
            let hit = Some(HitPart::TaskApprove(task.id, value));
            let face = skin::face(
                Face::Segment { selected },
                true,
                state.hover == hit,
                state.pressed == hit,
                false,
            );
            if selected || state.hover == hit {
                draw_round_box(
                    rt,
                    brush,
                    rect,
                    3.0 * s,
                    face.fill,
                    if selected { face.ink } else { face.edge },
                    s,
                );
            }
        }
    } else {
        let (s_bg, s_bd) = match task.status {
            TaskStatus::Running => (skin::control(), skin::muted()),
            TaskStatus::DoneExpanded | TaskStatus::Review { .. } => {
                (skin::control(), skin::accent())
            }
            TaskStatus::Failed => (skin::control(), skin::danger()),
            _ => (skin::low(), skin::edge()),
        };
        draw_round_box(rt, brush, r.status_area, 3.5 * s, s_bg, s_bd, s);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn paint_task_row_text(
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
        skin::success()
    } else {
        skin::text()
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
        if let Some(reason) = task.failure_reason() {
            draw_text_line(
                hdc,
                reason,
                r.prompt,
                skin::danger(),
                DT_LEFT | DT_END_ELLIPSIS,
            );
        } else if rejected {
            let _ = SelectObject(hdc, font_strike.into());
            draw_text_line(
                hdc,
                &task.summary_prompt(),
                r.prompt,
                skin::dim(),
                DT_LEFT | DT_END_ELLIPSIS,
            );
            let _ = SelectObject(hdc, font_norm.into());
        } else {
            draw_text_line(
                hdc,
                &task.summary_prompt(),
                r.prompt,
                skin::text(),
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
            skin::face(
                Face::Segment { selected: approved },
                true,
                false,
                false,
                false,
            )
            .ink,
            DT_CENTER,
        );
        let _ = SelectObject(hdc, if !approved { font_bold } else { font_norm }.into());
        draw_text_line(
            hdc,
            tr("pin-ai-approve-no"),
            no,
            skin::face(
                Face::Segment {
                    selected: !approved,
                },
                true,
                false,
                false,
                false,
            )
            .ink,
            DT_CENTER,
        );
        let _ = SelectObject(hdc, font_norm.into());
    } else if r.commit_circle.is_none() {
        let (txt, fg) = match task.status {
            TaskStatus::Running => (tr("pin-ai-status-running"), skin::muted()),
            TaskStatus::DoneExpanded | TaskStatus::Review { .. } => {
                (tr("pin-ai-status-expanded"), skin::accent())
            }
            TaskStatus::Failed => (tr("pin-ai-status-failed"), skin::danger()),
            _ => (tr("pin-ai-status-queued"), skin::muted()),
        };
        draw_text_line(hdc, txt, r.status_area, fg, DT_CENTER | DT_END_ELLIPSIS);
    }
}
