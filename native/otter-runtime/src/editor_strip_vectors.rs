//! Vector annotation coordinate transforms and degenerate geometry pruning for StripCut and StripInsert.
use crate::{
    editor::{EditError, Stroke, Tool},
    editor_strip_clip,
    raster_strip::Axis,
    rotation,
    text_annotation::{TextAnnotation, TextBox},
    viewport::Point,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VectorStripOp {
    Cut { axis: Axis, start: f32, end: f32 },
    Insert { axis: Axis, split: f32, delta: f32 },
}

pub fn transform_elements(
    elements: &[Stroke],
    crop_offset: (f32, f32),
    op: VectorStripOp,
) -> Result<Vec<Stroke>, EditError> {
    let mut out = Vec::with_capacity(elements.len());
    for s in elements {
        if s.effect_rect {
            out.extend(editor_strip_clip::clip_effect_rect_strip(
                s,
                crop_offset,
                op,
            )?);
        } else if let Some(next) = transform_stroke(s, crop_offset, op)? {
            out.push(next);
        }
    }
    Ok(out)
}

fn transform_stroke(
    stroke: &Stroke,
    off: (f32, f32),
    op: VectorStripOp,
) -> Result<Option<Stroke>, EditError> {
    if stroke.points.is_empty() {
        return Ok(None);
    }
    let lens_src = (stroke.tool == Tool::Magnifier)
        .then(|| stroke.lens_handles())
        .flatten()
        .map(|[s, c]| world_pt(s, c, stroke.rotation, off));
    let serial_tip = (stroke.tool == Tool::Serial)
        .then(|| stroke.serial_handles())
        .flatten()
        .map(|[c, t]| world_pt(t, c, stroke.rotation, off));

    let mut next = stroke.clone();
    for p in &mut next.points {
        *p = shift_pt(*p, off);
    }
    let axis = op.axis();
    let (min_c, max_c) = axis_bounds(&next.points, axis);
    let freehand = matches!(
        next.tool,
        Tool::Brush | Tool::Paintbrush | Tool::Highlighter | Tool::Mosaic | Tool::Blur
    ) && !next.effect_rect;
    let mut clip_shift = None;

    if freehand {
        match op {
            // Move whole freehand stroke by bbox center to prevent fake bridge lines across inserted gap.
            VectorStripOp::Insert { split, delta, .. } if (min_c + max_c) * 0.5 >= split => {
                shift_axis(&mut next.points, axis, delta);
                clip_shift = Some(delta);
            }
            VectorStripOp::Cut { .. } if op.cut_contains(min_c, max_c) => return Ok(None),
            VectorStripOp::Cut { .. } => map_all(&mut next.points, op),
            VectorStripOp::Insert { .. } => {
                clip_shift = Some(0.);
            }
        }
    } else if next.tool == Tool::Serial && next.points.len() == 2 {
        let center = (min_c + max_c) * 0.5;
        let shift = match op {
            VectorStripOp::Cut { start, end, .. } => {
                // Fixed-radius stamps anchored inside the cut band are removed with the cut strip.
                if center >= start && center < end {
                    return Ok(None);
                }
                op.map_coord(center) - center
            }
            VectorStripOp::Insert { split, delta, .. } if center >= split => delta,
            VectorStripOp::Insert { .. } => 0.0,
        };
        shift_axis(&mut next.points, axis, shift);
        clip_shift = Some(shift);
    } else {
        if op.cut_contains(min_c, max_c) {
            return Ok(None);
        }
        map_all(&mut next.points, op);
        let (w, h) = bbox_span(&next.points);
        let valid = if matches!(
            next.tool,
            Tool::Line | Tool::Arrow | Tool::Bezier | Tool::Polyline
        ) {
            next.points.len() >= 2 && w.hypot(h) >= 1.0
        } else if matches!(next.tool, Tool::Pan | Tool::Select | Tool::Eraser) {
            true
        } else {
            next.points.len() == 2 && w >= 1.0 && h >= 1.0
        };
        if !valid {
            return Ok(None);
        }
    }
    if !next.map_visual_clip(|p| {
        let mut p = shift_pt(p, off);
        if let Some(shift) = clip_shift {
            shift_axis(std::slice::from_mut(&mut p), axis, shift);
            p
        } else {
            op.map_pt(p)
        }
    })? {
        return Ok(None);
    }

    next.points.iter().try_for_each(|&p| validate_pt(p))?;
    if let Some(tip) = serial_tip {
        update_serial_tip(&mut next, map_valid(tip, op)?)?;
    }
    if next.tool == Tool::Text {
        if let Some(text) = &stroke.text {
            let (w, h) = bbox_span(&next.points);
            let (old_w, old_h) = bbox_span(&stroke.points);
            next.text = Some(transform_text(text, (w / old_w, h / old_h), off, op)?);
        }
    }
    if let Some(world_src) = lens_src {
        let mapped = map_valid(world_src, op)?;
        let next_center = rotation::center(&next.points);
        next.locate_source(rotation::rotate(mapped, next_center, -next.rotation))?;
    }
    Ok(Some(next))
}

fn transform_text(
    text: &TextAnnotation,
    scale: (f32, f32),
    off: (f32, f32),
    op: VectorStripOp,
) -> Result<TextAnnotation, EditError> {
    let mut out = text.clone();
    if let Some(tb) = text.geometry() {
        if scale != (1.0, 1.0) {
            let w = (tb.width() * scale.0).max(1.0);
            let pad = tb.padding().min(((w - 1.0) * 0.5).max(0.0));
            let nb = TextBox::new(w, pad).ok_or(EditError::InvalidPoint)?;
            out = out.with_geometry(Some(
                nb.with_min_height(tb.min_height() * scale.1)
                    .ok_or(EditError::InvalidPoint)?,
            ));
        }
    }
    if let Some(tip) = text.callout() {
        let mapped_tip = map_valid(shift_pt(tip, off), op)?;
        out = out
            .with_callout(mapped_tip)
            .ok_or(EditError::InvalidPoint)?;
        if !text.curve().is_empty() {
            let curve: Vec<Point> = text
                .curve()
                .iter()
                .map(|&pt| map_valid(shift_pt(pt, off), op))
                .collect::<Result<_, _>>()?;
            out = out.with_curve(&curve).ok_or(EditError::InvalidPoint)?;
        }
    }
    Ok(out)
}

impl VectorStripOp {
    pub(crate) fn axis(self) -> Axis {
        match self {
            Self::Cut { axis, .. } | Self::Insert { axis, .. } => axis,
        }
    }

    fn cut_contains(self, min_c: f32, max_c: f32) -> bool {
        matches!(self, Self::Cut { start, end, .. } if min_c >= start && max_c < end)
    }

    fn map_coord(self, c: f32) -> f32 {
        match self {
            Self::Insert { split, delta, .. } => {
                if c >= split {
                    c + delta
                } else {
                    c
                }
            }
            Self::Cut { start, end, .. } => {
                if c <= start {
                    c
                } else if c >= end {
                    c - (end - start)
                } else {
                    start
                }
            }
        }
    }

    pub(crate) fn map_pt(self, mut p: Point) -> Point {
        match self.axis() {
            Axis::Horizontal => p.y = self.map_coord(p.y),
            Axis::Vertical => p.x = self.map_coord(p.x),
        }
        p
    }
}

fn world_pt(p: Point, center: Point, rot: f32, off: (f32, f32)) -> Point {
    shift_pt(rotation::rotate(p, center, rot), off)
}

fn shift_pt(p: Point, off: (f32, f32)) -> Point {
    Point {
        x: p.x - off.0,
        y: p.y - off.1,
    }
}

pub(crate) fn shift_axis(points: &mut [Point], axis: Axis, delta: f32) {
    for p in points {
        match axis {
            Axis::Horizontal => p.y += delta,
            Axis::Vertical => p.x += delta,
        }
    }
}

fn map_all(points: &mut [Point], op: VectorStripOp) {
    for p in points {
        *p = op.map_pt(*p);
    }
}

fn map_valid(p: Point, op: VectorStripOp) -> Result<Point, EditError> {
    let mapped = op.map_pt(p);
    validate_pt(mapped)?;
    Ok(mapped)
}

pub(crate) fn axis_bounds(points: &[Point], axis: Axis) -> (f32, f32) {
    points
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &p| {
            let v = if axis == Axis::Horizontal { p.y } else { p.x };
            (lo.min(v), hi.max(v))
        })
}

fn bbox_span(points: &[Point]) -> (f32, f32) {
    let (min_x, max_x) = axis_bounds(points, Axis::Vertical);
    let (min_y, max_y) = axis_bounds(points, Axis::Horizontal);
    (max_x - min_x, max_y - min_y)
}

fn update_serial_tip(stroke: &mut Stroke, world_tip: Point) -> Result<(), EditError> {
    let r = (stroke.points[1].x - stroke.points[0].x) * 0.5;
    if r <= 0.0 {
        return Err(EditError::InvalidPoint);
    }
    let c = rotation::center(&stroke.points);
    let local = rotation::rotate(world_tip, c, -stroke.rotation);
    let rel = Point {
        x: (local.x - c.x) / r,
        y: (local.y - c.y) / r,
    };
    validate_pt(rel)?;
    stroke.serial_arrow_tip = (rel != Point::default()).then_some(rel);
    Ok(())
}

pub(crate) fn validate_pt(p: Point) -> Result<(), EditError> {
    (p.x.is_finite() && p.y.is_finite() && p.x.abs() <= 1_000_000.0 && p.y.abs() <= 1_000_000.0)
        .then_some(())
        .ok_or(EditError::InvalidPoint)
}
