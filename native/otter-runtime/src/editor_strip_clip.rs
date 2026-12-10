//! Convex polygon clipping and zero-overlap 4-vertex quad decomposition for `effect_rect`
//! redactions (`Tool::Mosaic` / `Tool::Blur`) across `CropView` materialization and `StripCut`/`StripInsert`.
use crate::{
    crop_geometry::Rect,
    editor::{effect_rect, EditError, Stroke, Tool},
    editor_strip_vectors::{axis_bounds, shift_axis, validate_pt, VectorStripOp},
    raster_strip::Axis,
    rotation::{self, Rotation},
    viewport::Point,
};

/// Prune strokes completely outside an active `CropView` and clip straddling
/// `effect_rect` quads to `frame`. A paint clip preserves the rest as editable
/// vectors without allowing discarded pixels to reappear in the new frame.
pub(crate) fn prepare_cropped_elements(
    elements: &[Stroke],
    frame: Option<Rect>,
) -> Result<Vec<Stroke>, EditError> {
    let Some(f) = frame else {
        return Ok(elements.to_vec());
    };
    let bounds = (
        f.x as f32,
        f.y as f32,
        (f.x + f.width) as f32,
        (f.y + f.height) as f32,
    );
    let mut out = Vec::with_capacity(elements.len());
    for s in elements.iter().filter(|s| !s.points.is_empty()) {
        if s.effect_rect {
            let mut p = baked_points(s);
            for (ax, b, ge) in [
                (Axis::Vertical, bounds.0, true),
                (Axis::Vertical, bounds.2, false),
                (Axis::Horizontal, bounds.1, true),
                (Axis::Horizontal, bounds.3, false),
            ] {
                p = clip_half_plane(&p, ax, b, ge);
            }
            let first_piece = out.len();
            emit_convex_quads(s, p, &mut out, first_piece)?;
        } else if let Some(clip) = paint_clip(s, f) {
            let mut next = s.clone();
            if let Some(clip) = clip {
                next.set_visual_clip(clip)?;
            }
            out.push(next);
        }
    }
    Ok(out)
}

/// Transform a 4-vertex `effect_rect` across `StripCut` or `StripInsert` without silently dropping surviving redactions.
pub(crate) fn clip_effect_rect_strip(
    stroke: &Stroke,
    off: (f32, f32),
    op: VectorStripOp,
) -> Result<Vec<Stroke>, EditError> {
    let pts: Vec<Point> = baked_points(stroke)
        .into_iter()
        .map(|p| Point {
            x: p.x - off.0,
            y: p.y - off.1,
        })
        .collect();
    if pts.len() != 4 {
        return Err(EditError::InvalidPoint);
    }
    let mut out = Vec::new();
    let (min_c, max_c) = axis_bounds(&pts, op.axis());
    if is_axis_aligned_rect(&pts) {
        if matches!(op, VectorStripOp::Cut { start, end, .. } if min_c >= start && max_c <= end) {
            return Ok(out);
        }
        let mapped = pts.into_iter().map(|p| op.map_pt(p)).collect();
        emit_convex_quads(stroke, mapped, &mut out, 0)?;
        return Ok(out);
    }
    match op {
        VectorStripOp::Cut { axis, start, end } => {
            emit_convex_quads(
                stroke,
                clip_half_plane(&pts, axis, start, false),
                &mut out,
                0,
            )?;
            let mut tail = clip_half_plane(&pts, axis, end, true);
            shift_axis(&mut tail, axis, -(end - start));
            emit_convex_quads(stroke, tail, &mut out, 0)?;
        }
        VectorStripOp::Insert { axis, split, delta } => {
            let mapped: Vec<Point> = pts.iter().map(|&p| op.map_pt(p)).collect();
            if max_c <= split || min_c >= split || effect_rect::valid(&mapped) {
                emit_convex_quads(stroke, mapped, &mut out, 0)?;
            } else {
                emit_convex_quads(
                    stroke,
                    clip_half_plane(&pts, axis, split, false),
                    &mut out,
                    0,
                )?;
                let mut tail = clip_half_plane(&pts, axis, split, true);
                shift_axis(&mut tail, axis, delta);
                emit_convex_quads(stroke, tail, &mut out, 0)?;
            }
        }
    }
    Ok(out)
}

fn baked_points(s: &Stroke) -> Vec<Point> {
    if s.rotation == 0.0 {
        return s.points.clone();
    }
    let rot = Rotation::new(rotation::center(&s.points), s.rotation);
    s.points.iter().map(|&p| rot.apply(p)).collect()
}

fn paint_clip(s: &Stroke, mut frame: Rect) -> Option<Option<Rect>> {
    if let Some(previous) = s.visual_clip() {
        let x = frame.x.max(previous.x);
        let y = frame.y.max(previous.y);
        frame = Rect {
            x,
            y,
            width: (frame.x + frame.width).min(previous.x + previous.width) - x,
            height: (frame.y + frame.height).min(previous.y + previous.height) - y,
        };
        if frame.width <= 0. || frame.height <= 0. {
            return None;
        }
    }
    // Text glyph overhang and callout leaders require the actual renderer;
    // keep them behind a clip rather than treating layout anchors as paint.
    if matches!(s.tool, Tool::Text | Tool::Magnifier) || s.tool.spotlight() {
        return Some(Some(frame));
    }
    let bounds = crate::group_bounds::bounds(s)?;
    // Include the outline (including mitered paths) and AA fringe.
    let pad = 1.
        + f64::from(s.width)
            * if matches!(
                s.tool,
                Tool::Rectangle | Tool::Ellipse | Tool::RoundedRectangle | Tool::Serial
            ) {
                1.
            } else {
                5.
            };
    let [l, t] = [bounds.low.x, bounds.low.y].map(|v| f64::from(v) - pad);
    let [r, b] = [bounds.high.x, bounds.high.y].map(|v| f64::from(v) + pad);
    let (right, bottom) = (frame.x + frame.width, frame.y + frame.height);
    if r <= frame.x || l >= right || b <= frame.y || t >= bottom {
        return None;
    }
    if !s.tool.spotlight()
        && s.visual_clip().is_none()
        && l >= frame.x
        && t >= frame.y
        && r <= right
        && b <= bottom
    {
        Some(None)
    } else {
        Some(Some(frame))
    }
}

fn is_axis_aligned_rect(p: &[Point]) -> bool {
    p.len() == 4
        && (0..4).all(|i| {
            let (a, b) = (p[i], p[(i + 1) % 4]);
            (a.x - b.x).abs() <= 1e-4 || (a.y - b.y).abs() <= 1e-4
        })
}

fn clip_half_plane(poly: &[Point], axis: Axis, bound: f32, keep_ge: bool) -> Vec<Point> {
    let coord = |p: Point| if axis == Axis::Horizontal { p.y } else { p.x };
    let inside = |p: Point| {
        if keep_ge {
            coord(p) >= bound
        } else {
            coord(p) <= bound
        }
    };
    let mut out = Vec::with_capacity(poly.len() + 1);
    for i in 0..poly.len() {
        let (a, b) = (poly[(i + poly.len() - 1) % poly.len()], poly[i]);
        if inside(a) != inside(b) {
            let (ca, cb) = (f64::from(coord(a)), f64::from(coord(b)));
            let d = cb - ca;
            let t = if d.abs() <= 1e-12 {
                0.0
            } else {
                ((f64::from(bound) - ca) / d).clamp(0.0, 1.0)
            };
            let lerp = |u: f32, v: f32| (f64::from(u) + (f64::from(v) - f64::from(u)) * t) as f32;
            let (x, y) = if axis == Axis::Horizontal {
                (lerp(a.x, b.x), bound)
            } else {
                (bound, lerp(a.y, b.y))
            };
            out.push(Point { x, y });
        }
        if inside(b) {
            out.push(b);
        }
    }
    out
}

fn emit_convex_quads(
    template: &Stroke,
    raw: Vec<Point>,
    out: &mut Vec<Stroke>,
    first_piece: usize,
) -> Result<(), EditError> {
    let poly = clean_convex(raw);
    let ((x0, x1), (y0, y1)) = (
        axis_bounds(&poly, Axis::Vertical),
        axis_bounds(&poly, Axis::Horizontal),
    );
    if poly.len() < 3 || (x1 - x0) < 1.0 || (y1 - y0) < 1.0 || polygon_area(&poly) < 0.5 {
        return Ok(());
    }
    for q in decompose_to_quads(&poly) {
        q.iter().try_for_each(|&p| validate_pt(p))?;
        if !effect_rect::valid(&q) {
            return Err(EditError::InvalidPoint);
        }
        let mut piece = template.clone();
        piece.rotation = 0.0;
        piece.points = q.to_vec();
        // Only one output of the whole operation retains the source identity,
        // even when earlier/later half-planes are emitted separately.
        if out.len() != first_piece {
            piece.refresh_identity()?;
        }
        out.push(piece);
    }
    Ok(())
}

fn clean_convex(raw: Vec<Point>) -> Vec<Point> {
    let mut d: Vec<Point> = Vec::with_capacity(raw.len());
    for p in raw {
        if d.last()
            .is_none_or(|&q| (p.x - q.x).hypot(p.y - q.y) > 1e-4)
        {
            d.push(p);
        }
    }
    while d.len() > 1 && (d[0].x - d.last().unwrap().x).hypot(d[0].y - d.last().unwrap().y) <= 1e-4
    {
        d.pop();
    }
    while d.len() >= 3 {
        let n = d.len();
        let Some(idx) = (0..n).find(|&i| {
            let (a, b, c) = (d[(i + n - 1) % n], d[i], d[(i + 1) % n]);
            let cr = (f64::from(b.x) - f64::from(a.x)) * (f64::from(c.y) - f64::from(b.y))
                - (f64::from(b.y) - f64::from(a.y)) * (f64::from(c.x) - f64::from(b.x));
            cr.abs() <= 1e-4
        }) else {
            break;
        };
        d.remove(idx);
    }
    d
}

fn decompose_to_quads(v: &[Point]) -> Vec<[Point; 4]> {
    let mid = |a: Point, b: Point| Point {
        x: ((a.x as f64 + b.x as f64) * 0.5) as f32,
        y: ((a.y as f64 + b.y as f64) * 0.5) as f32,
    };
    let (mut rem, mut out) = (v.to_vec(), Vec::new());
    while rem.len() > 6 {
        out.push([rem[0], rem[1], rem[2], rem[3]]);
        rem.drain(1..3);
    }
    match rem.as_slice() {
        [v0, v1, v2] => {
            let (m01, m12, m20) = (mid(*v0, *v1), mid(*v1, *v2), mid(*v2, *v0));
            let gx = ((v0.x as f64 + v1.x as f64 + v2.x as f64) / 3.0) as f32;
            let gy = ((v0.y as f64 + v1.y as f64 + v2.y as f64) / 3.0) as f32;
            let g = Point { x: gx, y: gy };
            out.extend([[*v0, m01, g, m20], [*v1, m12, g, m01], [*v2, m20, g, m12]]);
        }
        [v0, v1, v2, v3] => out.push([*v0, *v1, *v2, *v3]),
        [v0, v1, v2, v3, v4] => {
            let m = mid(*v2, *v3);
            out.extend([[*v0, *v1, *v2, m], [*v0, m, *v3, *v4]]);
        }
        [v0, v1, v2, v3, v4, v5] => out.extend([[*v0, *v1, *v2, *v3], [*v0, *v3, *v4, *v5]]),
        _ => {}
    }
    out
}

fn polygon_area(v: &[Point]) -> f64 {
    let sum: f64 = (0..v.len())
        .map(|i| {
            let (a, b) = (v[i], v[(i + 1) % v.len()]);
            a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64
        })
        .sum();
    0.5 * sum.abs()
}
