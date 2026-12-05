//! Direct2D rendering for straight and freehand-curved callout leader lines and arrowheads.
use crate::viewport::Viewport;
use windows::Win32::Graphics::Direct2D::{Common::*, *};

unsafe fn leader(
    t: &ID2D1RenderTarget,
    b: &ID2D1SolidColorBrush,
    edge: D2D_POINT_2F,
    tip: D2D_POINT_2F,
    weight: f32,
    scale: f32,
) {
    let (dx, dy) = (tip.x - edge.x, tip.y - edge.y);
    let length = dx.hypot(dy);
    if length <= f32::EPSILON {
        return;
    }
    t.DrawLine(edge, tip, b, weight, None);
    let k = 7. * scale / length;
    for side in [-0.5, 0.5] {
        let wing = D2D_POINT_2F {
            x: tip.x - k * (dx - side * dy),
            y: tip.y - k * (dy + side * dx),
        };
        t.DrawLine(tip, wing, b, weight, None);
    }
}

pub(in crate::desktop) unsafe fn tail(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    s: &crate::editor::Stroke,
    v: Viewport,
) -> windows::core::Result<()> {
    let Some(points) = s.callout_triangle() else {
        return Ok(());
    };
    let [a_box, b_box] = s.points.as_slice() else {
        return Ok(());
    };
    let hx = (b_box.x - a_box.x).abs() * 0.5;
    let hy = (b_box.y - a_box.y).abs() * 0.5;
    let [a, b, c] = points.map(|p| D2D_POINT_2F {
        x: v.origin.x + p.x * v.scale,
        y: v.origin.y + p.y * v.scale,
    });
    let mut edge = D2D_POINT_2F {
        x: (a.x + c.x) * 0.5,
        y: (a.y + c.y) * 0.5,
    };
    let center = crate::rotation::center(&s.points);
    let mut exited = false;
    let mut previous = edge;
    for &p in s.text.as_ref().unwrap().curve() {
        let local = crate::rotation::rotate(p, center, -s.rotation);
        if !exited && (local.x - center.x).abs() <= hx && (local.y - center.y).abs() <= hy {
            continue;
        }
        exited = true;
        let to = D2D_POINT_2F {
            x: v.origin.x + local.x * v.scale,
            y: v.origin.y + local.y * v.scale,
        };
        target.DrawLine(edge, to, brush, 2. * v.scale, None);
        if (to.x - edge.x).hypot(to.y - edge.y) > f32::EPSILON {
            previous = edge;
        }
        edge = to;
    }
    if (edge.x - b.x).hypot(edge.y - b.y) <= f32::EPSILON {
        edge = previous;
    }
    leader(target, brush, edge, b, 2. * v.scale, v.scale);
    Ok(())
}

/// Paint only the callout tail and bubble border on the host canvas while inline EDIT owns the box fill and text.
pub(in crate::desktop) unsafe fn draw_inline_frame(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    stroke: &crate::editor::Stroke,
    viewport: Viewport,
) -> windows::core::Result<()> {
    let Some(text) = &stroke.text else {
        return Ok(());
    };
    let (Some(start), Some(end)) = (stroke.points.first(), stroke.points.get(1)) else {
        return Ok(());
    };
    let box_rect = D2D_RECT_F {
        left: viewport.origin.x + start.x.min(end.x) * viewport.scale,
        top: viewport.origin.y + start.y.min(end.y) * viewport.scale,
        right: viewport.origin.x + start.x.max(end.x) * viewport.scale,
        bottom: viewport.origin.y + start.y.max(end.y) * viewport.scale,
    };
    let radius = if text.geometry().is_some() && stroke.corner_radius > 0.0 {
        (stroke.corner_radius * viewport.scale)
            .min((box_rect.right - box_rect.left).min(box_rect.bottom - box_rect.top) * 0.5)
    } else {
        0.0
    };
    let prev = brush.GetColor();
    if let Some((crate::stroke_style::Color(lr, lg, lb), la)) =
        text.leader_color().filter(|(_, a)| *a > 0.0)
    {
        brush.SetColor(&D2D1_COLOR_F {
            r: f32::from(lr) / 255.0,
            g: f32::from(lg) / 255.0,
            b: f32::from(lb) / 255.0,
            a: la,
        });
        tail(target, brush, stroke, viewport)?;
        let border_w = 1.6 * viewport.scale;
        if radius > 0.0 {
            target.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: box_rect,
                    radiusX: radius,
                    radiusY: radius,
                },
                brush,
                border_w,
                None,
            );
        } else if text.geometry().is_some() {
            target.DrawRectangle(&box_rect, brush, border_w, None);
        }
    } else if let Some(crate::stroke_style::Color(r, g, b)) =
        stroke.fill.filter(|_| stroke.visible_fill())
    {
        brush.SetColor(&D2D1_COLOR_F {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: stroke.paint_alpha.fill(),
        });
        tail(target, brush, stroke, viewport)?;
    }
    brush.SetColor(&prev);
    Ok(())
}
