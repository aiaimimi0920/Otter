//! Vector annotation 90-degree coordinate transforms into normalized `(H, W)` visible canvas space.
//! Preserves horizontal upright text/callouts/serial badges, convex redaction quads, and magnifier targets.
use super::super::*;
use crate::{crop_geometry::Rect, raster_rotate90::Turn90, rotation};

impl Stroke {
    pub fn rotated90_in_frame(&self, frame: Rect, turn: Turn90) -> Result<Self, EditError> {
        self.rotated90_with_text_metrics(frame, turn, None)
    }

    pub fn rotated90_with_text_metrics(
        &self,
        frame: Rect,
        turn: Turn90,
        metrics: Option<TextFlipMetrics>,
    ) -> Result<Self, EditError> {
        if !frame.x.is_finite()
            || !frame.y.is_finite()
            || !frame.width.is_finite()
            || !frame.height.is_finite()
            || frame.width <= 0.0
            || frame.height <= 0.0
        {
            return Err(EditError::InvalidPoint);
        }
        let map_pt = |p: Point| -> Point {
            let lx = p.x as f64 - frame.x;
            let ly = p.y as f64 - frame.y;
            match turn {
                Turn90::Clockwise => Point {
                    x: (frame.height - ly) as f32,
                    y: lx as f32,
                },
                Turn90::CounterClockwise => Point {
                    x: ly as f32,
                    y: (frame.width - lx) as f32,
                },
            }
        };

        let world_lens_src = self
            .lens_handles()
            .map(|[src, c]| rotation::rotate(src, c, self.rotation));
        let world_serial_tip = self
            .serial_handles()
            .map(|[c, tip]| rotation::rotate(tip, c, self.rotation));

        let mut result = self.clone();
        if !result.map_visual_clip(&map_pt)? {
            return Err(EditError::InvalidPoint);
        }
        match self.tool {
            Tool::Text => rotate_text_stroke(self, &mut result, metrics, &map_pt)?,
            Tool::Serial => {
                translate_two_point_center(self, &mut result, &map_pt)?;
            }
            Tool::Triangle | Tool::Polygon => {
                translate_two_point_center(self, &mut result, &map_pt)?;
                result.rotation = advance_deg(self.rotation, turn);
            }
            Tool::Rectangle
            | Tool::RoundedRectangle
            | Tool::Ellipse
            | Tool::SpotRect
            | Tool::SpotRounded
            | Tool::SpotEllipse
            | Tool::Magnifier => {
                if self.points.len() != 2 {
                    return Err(EditError::InvalidPoint);
                }
                if self.rotation == 0.0 {
                    let a = map_pt(self.points[0]);
                    let b = map_pt(self.points[1]);
                    result.points[0] = Point {
                        x: a.x.min(b.x),
                        y: a.y.min(b.y),
                    };
                    result.points[1] = Point {
                        x: a.x.max(b.x),
                        y: a.y.max(b.y),
                    };
                } else {
                    translate_two_point_center(self, &mut result, &map_pt)?;
                    result.rotation = advance_deg(self.rotation, turn);
                }
            }
            _ => {
                for p in &mut result.points {
                    *p = map_pt(*p);
                }
            }
        }

        for &p in &result.points {
            validate(p)?;
        }
        if let Some(world_tip) = world_serial_tip {
            let next_tip = map_pt(world_tip);
            validate(next_tip)?;
            let next_center = rotation::center(&result.points);
            result.set_tip(rotation::rotate(next_tip, next_center, -result.rotation))?;
        }
        if let Some(world_src) = world_lens_src {
            let next_src = map_pt(world_src);
            validate(next_src)?;
            let next_center = rotation::center(&result.points);
            result.locate_source(rotation::rotate(next_src, next_center, -result.rotation))?;
        }
        Ok(result)
    }
}

fn translate_two_point_center(
    src: &Stroke,
    dst: &mut Stroke,
    map_pt: &impl Fn(Point) -> Point,
) -> Result<(), EditError> {
    if src.points.len() != 2 {
        return Err(EditError::InvalidPoint);
    }
    let center = Point {
        x: ((src.points[0].x as f64 + src.points[1].x as f64) * 0.5) as f32,
        y: ((src.points[0].y as f64 + src.points[1].y as f64) * 0.5) as f32,
    };
    let next_center = map_pt(center);
    let dx = next_center.x - center.x;
    let dy = next_center.y - center.y;
    for p in &mut dst.points {
        p.x += dx;
        p.y += dy;
    }
    Ok(())
}

fn rotate_text_stroke(
    src: &Stroke,
    dst: &mut Stroke,
    metrics: Option<TextFlipMetrics>,
    map_pt: &impl Fn(Point) -> Point,
) -> Result<(), EditError> {
    let text = src.text.as_ref().ok_or(EditError::InvalidPoint)?;
    if src.points.len() != 2 {
        return Err(EditError::InvalidPoint);
    }
    // Text and callout boxes never turn 90 degrees vertical/upside-down: preserve existing box tilt only.
    if text.geometry().is_some() {
        translate_two_point_center(src, dst, map_pt)?;
        if let Some(tip) = text.callout() {
            let next_tip = map_pt(tip);
            validate(next_tip)?;
            let mut next_curve = Vec::with_capacity(text.curve().len());
            for &pt in text.curve() {
                let mapped = map_pt(pt);
                validate(mapped)?;
                next_curve.push(mapped);
            }
            dst.text = Some(
                text.clone()
                    .with_callout(next_tip)
                    .ok_or(EditError::InvalidPoint)?
                    .with_curve(&next_curve)
                    .ok_or(EditError::InvalidPoint)?,
            );
        }
        return Ok(());
    }
    dst.rotation = 0.0;
    let metrics = metrics.ok_or(EditError::InvalidPoint)?;
    if !metrics.advance_width.is_finite()
        || metrics.advance_width < 0.0
        || !metrics.left_inset.is_finite()
        || !metrics.baseline_from_top.is_finite()
        || metrics.baseline_from_top < 0.0
        || !metrics.layout_height.is_finite()
        || metrics.layout_height <= 0.0
    {
        return Err(EditError::InvalidPoint);
    }
    let start = src.points[0];
    let half_x = metrics.left_inset as f64 + metrics.advance_width as f64 * 0.5;
    let half_y = metrics.layout_height as f64 * 0.5;
    let vis_center = Point {
        x: (start.x as f64 + half_x) as f32,
        y: (start.y as f64 + half_y) as f32,
    };
    let next_vis = map_pt(vis_center);
    let dx = (next_vis.x as f64 - half_x - start.x as f64) as f32;
    let dy = (next_vis.y as f64 - half_y - start.y as f64) as f32;
    for p in &mut dst.points {
        p.x += dx;
        p.y += dy;
    }
    Ok(())
}

fn advance_deg(deg: f32, turn: Turn90) -> f32 {
    let delta = match turn {
        Turn90::Clockwise => 90.0,
        Turn90::CounterClockwise => 270.0,
    };
    let angle = (deg + delta).rem_euclid(360.0);
    if angle == 0.0 {
        0.0
    } else {
        angle
    }
}
