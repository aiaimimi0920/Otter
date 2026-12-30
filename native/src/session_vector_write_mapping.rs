//! Editor -> window DIPs -> physical pixels -> session-local logical units; the window-geometry owner writes screen position separately.
use super::*;
use crate::text_annotation::TextAnnotation;

pub(super) fn kind(stroke: &Stroke) -> Result<&'static str, Error> {
    Ok(match stroke.tool {
        Tool::Rectangle => "rect",
        Tool::SpotRect => "spotlight-rect",
        Tool::Magnifier => "magnifier",
        Tool::SpotRounded => "spotlight-round",
        Tool::SpotEllipse => "spotlight-ellipse",
        Tool::RoundedRectangle => "round-rect",
        Tool::Ellipse => "ellipse",
        Tool::Triangle => "triangle",
        Tool::Polygon => "polygon",
        Tool::Line => "line",
        Tool::Arrow => "arrow",
        Tool::Bezier => "bezier",
        Tool::Polyline => "polyline",
        Tool::Brush | Tool::Paintbrush => "brush",
        Tool::Highlighter => "highlighter",
        Tool::Text if stroke.text.as_ref().and_then(|t| t.callout()).is_some() => "text-callout",
        Tool::Text if stroke.text.as_ref().and_then(|t| t.geometry()).is_some() => "text-box",
        Tool::Text => "text",
        Tool::Serial if stroke.serial_arrow_tip.is_some() => "serial-arrow",
        Tool::Serial => "serial",
        Tool::Mosaic if stroke.solid_mask.is_some() && stroke.effect_rect => "solid-rect",
        Tool::Mosaic if stroke.solid_mask.is_some() => "solid",
        Tool::Mosaic if stroke.mosaic_mode == crate::stroke_style::MosaicMode::Pixelate => {
            if stroke.effect_rect {
                "pixelate-rect"
            } else {
                "pixelate"
            }
        }
        Tool::Mosaic if stroke.effect_rect => "mosaic-rect",
        Tool::Blur if stroke.effect_rect => "blur-rect",
        Tool::Mosaic => "mosaic",
        Tool::Blur => "blur",
        Tool::MagicEraser => "magic-eraser",
        Tool::Simplify => "ui-simplify",
        _ => return Err(Error::Unsupported),
    })
}

// Only font measurement is caller-specific. Keep the serialized fields shared.
pub(super) fn write_text(
    object: &mut Fields,
    style: &mut Fields,
    stroke: &Stroke,
    a: Point,
    b: Point,
    baseline: &mut dyn FnMut(&TextAnnotation) -> Result<f32, Error>,
) -> Result<(), Error> {
    let text = stroke.text.as_ref().ok_or(Error::Shape)?;
    if let Some(tip) = stroke.serial_arrow_tip {
        otter_core::btree::put_json(object, "serialArrowTip", point_value(tip)?);
        otter_core::btree::put_json(object, "bold", text.bold().into());
    }
    if text.geometry().is_some() && stroke.tool != Tool::Text {
        return Err(Error::Unsupported);
    }
    // Validate the unscaled box before asking the host to measure its baseline.
    dimensions(object, text)?;
    if text.geometry().is_some() {
        callout(object, text, Ok)?;
        otter_core::btree::put_json(object, "bold", text.bold().into());
    } else if stroke.tool == Tool::Text && text.bold() {
        return Err(Error::Unsupported);
    }
    if stroke.tool == Tool::Text {
        text_alignment(object, text);
        anchor(object, text, a, baseline)?;
    } else {
        let radius = (b.x - a.x) / 2.0;
        if (b.y - a.y - radius * 2.0).abs() > 0.001 {
            return Err(Error::Geometry);
        }
        if !(0.0..=1_000_000.0).contains(&radius) {
            return Err(Error::Unsupported);
        }
        otter_core::btree::put_json(style, "cornerRadius", finite(radius)?);
        otter_core::btree::put_json(object, "x", finite(a.x)?);
        otter_core::btree::put_json(object, "y", finite(a.y + text.font_size() / 2.0 + radius)?);
    }
    otter_core::btree::put_json(object, "text", text.content().into());
    otter_core::btree::put_json(object, "fontFamily", text.family().into());
    otter_core::btree::put_json(object, "rotation", finite(stroke.rotation)?);
    Ok(())
}

fn dimensions(object: &mut Fields, text: &TextAnnotation) -> Result<(), Error> {
    otter_core::btree::put_json(object, "fontSize", finite(text.font_size())?);
    if let Some(b) = text.geometry() {
        otter_core::btree::put_json(object, "boxWidth", finite(b.width())?);
        if b.min_height() > 0.0 {
            otter_core::btree::put_json(object, "boxHeight", finite(b.min_height())?);
        }
        otter_core::btree::put_json(object, "boxPadding", finite(b.padding())?);
    }
    Ok(())
}

fn anchor(
    object: &mut Fields,
    text: &TextAnnotation,
    start: Point,
    baseline: &mut dyn FnMut(&TextAnnotation) -> Result<f32, Error>,
) -> Result<(), Error> {
    let base = baseline(text)?;
    if !base.is_finite() || base < 0.0 {
        return Err(Error::Geometry);
    }
    otter_core::btree::put_json(object, "x", finite(start.x + text.padding())?);
    otter_core::btree::put_json(object, "y", finite(start.y + base)?);
    Ok(())
}

fn callout(
    object: &mut Map<String, Value>,
    text: &crate::text_annotation::TextAnnotation,
    transform: impl Fn(Point) -> Result<Point, Error>,
) -> Result<(), Error> {
    let encode = |p| point_value(transform(p)?);
    if let Some(tip) = text.callout() {
        otter_core::btree::put_json(object, "calloutTip", encode(tip)?);
        if let Some((rgb, alpha)) = text.leader_color() {
            otter_core::btree::put_json(object, "leaderColor", color(rgb, alpha).into());
        }
        if !text.curve().is_empty() {
            let mut curve = Vec::with_capacity(text.curve().len());
            for &point in text.curve() {
                curve.push(encode(point)?);
            }
            otter_core::btree::put_json(object, "calloutCurve", Value::Array(curve));
        }
    }
    Ok(())
}
fn text_alignment(object: &mut Map<String, Value>, text: &crate::text_annotation::TextAnnotation) {
    if text.align_h() != crate::text_annotation::TextAlignH::Left {
        otter_core::btree::put_json(object, "alignH", text.align_h().as_str().into());
    }
    if text.align_v() != crate::text_annotation::TextAlignV::Top {
        otter_core::btree::put_json(object, "alignV", text.align_v().as_str().into());
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Mapping {
    scale: f32,
    offset: Point,
}
impl Mapping {
    /// For bounded affine seams only; ordinary saves still construct from explicit viewport/annotation frames.
    pub fn from_components(scale: f32, offset: Point) -> Result<Self, Error> {
        if scale <= 0.0 {
            return Err(Error::Geometry);
        }
        validate(scale)?;
        validate(offset.x)?;
        validate(offset.y)?;
        Ok(Self { scale, offset })
    }
    pub fn components(self) -> (f32, Point) {
        (self.scale, self.offset)
    }
    pub fn inverse(self) -> Result<Self, Error> {
        Self::from_components(
            1.0 / self.scale,
            Point {
                x: -self.offset.x / self.scale,
                y: -self.offset.y / self.scale,
            },
        )
    }
    pub fn then(self, next: Self) -> Result<Self, Error> {
        Self::from_components(self.scale * next.scale, next.point(self.offset)?)
    }
    /// Save minimized annotations in the expanded reference frame; window fields own cropOffset, so do not subtract it again here.
    /// Current mainline styles have scalar stroke/font sizes only; nonuniform transforms must not pretend to serialize losslessly.
    pub fn from_annotation_frame(
        frame: Option<crate::crop_geometry::Rect>,
        target: crate::crop_geometry::Size,
    ) -> Result<Self, Error> {
        let frame = frame.unwrap_or(crate::crop_geometry::Rect {
            x: 0.0,
            y: 0.0,
            width: target.width,
            height: target.height,
        });
        if ![
            frame.x,
            frame.y,
            frame.width,
            frame.height,
            target.width,
            target.height,
        ]
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 1_000_000.0)
            || frame.width <= 0.0
            || frame.height <= 0.0
            || target.width <= 0.0
            || target.height <= 0.0
        {
            return Err(Error::Geometry);
        }
        let sx = target.width / frame.width;
        let sy = target.height / frame.height;
        // Tolerate only numerical error invisible to f32 conversion, never use tolerance to conceal actual unequal axis scaling.
        if sx as f32 != sy as f32 {
            return Err(Error::Unsupported);
        }
        Self::from_components(
            sx as f32,
            Point {
                x: (-frame.x * sx) as f32,
                y: (-frame.y * sy) as f32,
            },
        )
    }
    pub fn from_viewport(
        view: crate::viewport::Viewport,
        dpi: u32,
        space: crate::session_placement::Space,
    ) -> Result<Self, Error> {
        if dpi == 0
            || !space.scale.is_finite()
            || space.scale <= 0.0
            || !view.scale.is_finite()
            || view.scale <= 0.0
        {
            return Err(Error::Geometry);
        }
        let factor = f64::from(dpi) / 96.0 / space.scale;
        Self::from_components(
            (f64::from(view.scale) * factor) as f32,
            Point {
                x: (f64::from(view.origin.x) * factor) as f32,
                y: (f64::from(view.origin.y) * factor) as f32,
            },
        )
    }
    pub fn point(self, point: Point) -> Result<Point, Error> {
        let p = Point {
            x: point.x * self.scale + self.offset.x,
            y: point.y * self.scale + self.offset.y,
        };
        validate(p.x)?;
        validate(p.y)?;
        Ok(p)
    }
    pub(super) fn apply(
        self,
        stroke: &Stroke,
        start: Point,
        value: &mut Value,
        baseline: &mut impl FnMut(&crate::text_annotation::TextAnnotation) -> Result<f32, Error>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), Error> {
        let object = value.as_object_mut().ok_or(Error::Shape)?;
        for (key, offset) in [("x", self.offset.x), ("y", self.offset.y)] {
            field(object, key, self.scale, offset)?;
        }
        for key in ["w", "h", "brushWidth", "strength"] {
            field(object, key, self.scale, 0.0)?;
        }
        if let Some(Value::Array(points)) = object.get_mut("points") {
            for point in points {
                check(cancelled)?;
                let point = point.as_object_mut().ok_or(Error::Shape)?;
                field(point, "x", self.scale, self.offset.x)?;
                field(point, "y", self.scale, self.offset.y)?;
            }
        }
        self.finish(stroke, start, object, baseline)
    }

    fn finish(
        self,
        stroke: &Stroke,
        start: Point,
        object: &mut Fields,
        baseline: &mut dyn FnMut(&TextAnnotation) -> Result<f32, Error>,
    ) -> Result<(), Error> {
        if let Some(text) = &stroke.text {
            callout(object, text, |p| self.point(p))?;
            let text = text.scaled(self.scale).ok_or(Error::Unsupported)?;
            dimensions(object, &text)?;
            if stroke.tool == Tool::Text {
                // Mainline text's 4px anchor offset is not document content and must not repeatedly grow with canvas scaling.
                anchor(object, &text, self.point(start)?, baseline)?;
            }
        }
        let style = object
            .get_mut("style")
            .and_then(Value::as_object_mut)
            .ok_or(Error::Shape)?;
        for key in ["width", "cornerRadius"] {
            field(style, key, self.scale, 0.0)?;
        }
        let width = number(style.get("width").ok_or(Error::Shape)?)?;
        let radius = number(style.get("cornerRadius").ok_or(Error::Shape)?)?;
        let valid = crate::stroke_style::StrokeStyle::restored(width, stroke.color)
            .ok_or(Error::Unsupported)?;
        if stroke.tool == Tool::Serial {
            if !(0.0..=1_000_000.0).contains(&radius) {
                return Err(Error::Unsupported);
            }
        } else if valid.with_corner_radius_value(radius).is_none() {
            return Err(Error::Unsupported);
        }
        if matches!(stroke.tool, Tool::Blur | Tool::Mosaic) && stroke.solid_mask.is_none() {
            let strength = number(object.get("strength").ok_or(Error::Shape)?)?;
            if (stroke.tool == Tool::Blur && !(1.0..=64.0).contains(&strength))
                || (stroke.tool == Tool::Mosaic
                    && if stroke.effect_rect {
                        strength <= 0.0
                    } else {
                        strength < 2.0 || strength.fract() != 0.0
                    })
            {
                return Err(Error::Unsupported);
            }
        }
        Ok(())
    }
}
fn number(value: &Value) -> Result<f32, Error> {
    let value = value.as_f64().ok_or(Error::Geometry)? as f32;
    validate(value)?;
    Ok(value)
}
fn field(object: &mut Map<String, Value>, key: &str, scale: f32, offset: f32) -> Result<(), Error> {
    if let Some(value) = object.get_mut(key) {
        *value = finite(number(value)? * scale + offset)?;
    }
    Ok(())
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_vector_write_mapping_tests.rs"]
mod tests;
