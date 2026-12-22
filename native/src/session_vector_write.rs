//! Write native annotations in mainline format; merge extension fields by stable ID without touching disk or the current editor.
use crate::{
    editor::{Editor, Stroke, Tool},
    stroke_style::{Color, DashPattern},
    viewport::Point,
};
use serde_json::{json, value::RawValue, Map, Value};
#[path = "session_vector_write_frame.rs"]
pub mod frame;
#[path = "session_vector_write_inpaint.rs"]
mod inpaint;
pub use frame::{encode_visible, Visible};
#[path = "session_vector_write_mapping.rs"]
pub mod mapping;
pub use mapping::Mapping;
#[path = "session_vector_write_order.rs"]
pub mod order;

const LIMIT: usize = 8 * 1024 * 1024;
#[derive(Debug, PartialEq)]
pub enum Error {
    Cancelled,
    Shape,
    Identity,
    Geometry,
    Unsupported,
    Budget,
}

/// Callers provide baselines measured in the same font environment as import; drafts never enter persistent snapshots.
/// This layer emits Editor coordinates; session wrappers must save matching source-frame/crop mappings rather than directly replacing legacy cropped-session fields.
pub fn encode(
    editor: &Editor,
    original: Option<&RawValue>,
    baseline: impl FnMut(&crate::text_annotation::TextAnnotation) -> Result<f32, Error>,
) -> Result<Vec<u8>, Error> {
    encode_origin(editor, original, Point::default(), baseline)
}

// Both synchronous entry points use one function item so they share the same writer instance.
fn never_cancelled() -> bool {
    false
}

fn encode_origin(
    editor: &Editor,
    original: Option<&RawValue>,
    origin: Point,
    baseline: impl FnMut(&crate::text_annotation::TextAnnotation) -> Result<f32, Error>,
) -> Result<Vec<u8>, Error> {
    encode_impl(editor, original, origin, None, baseline, &never_cancelled)
}
/// Emit ordinary-viewport annotations in session logical units; mapping already includes crop/translation, so never subtract visible-frame origin again.
/// Minimized windows use different image and annotation viewports; callers must not pass their display viewport directly here.
pub fn encode_mapped(
    editor: &Editor,
    original: Option<&RawValue>,
    mapping: Mapping,
    baseline: impl FnMut(&crate::text_annotation::TextAnnotation) -> Result<f32, Error>,
) -> Result<Vec<u8>, Error> {
    encode_mapped_cancellable(editor, original, mapping, baseline, never_cancelled)
}
/// Background save entry point; callbacks observe cancellation only, without changing editors or publishing output.
pub fn encode_mapped_cancellable(
    editor: &Editor,
    original: Option<&RawValue>,
    mapping: Mapping,
    baseline: impl FnMut(&crate::text_annotation::TextAnnotation) -> Result<f32, Error>,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<u8>, Error> {
    encode_impl(
        editor,
        original,
        Point::default(),
        Some(mapping),
        baseline,
        &cancelled,
    )
}
fn encode_impl(
    editor: &Editor,
    original: Option<&RawValue>,
    origin: Point,
    mapping: Option<Mapping>,
    mut baseline: impl FnMut(&crate::text_annotation::TextAnnotation) -> Result<f32, Error>,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<u8>, Error> {
    check(cancelled)?;
    validate(origin.x)?;
    validate(origin.y)?;
    let (mut root, old_elements, mut order) = prepare(editor, original)?;
    let mut previous = std::collections::HashMap::with_capacity(old_elements.len());
    for mut element in old_elements {
        check(cancelled)?;
        // Use the owned ID as the lookup key. Matched entries get their ID from the stroke.
        let Some(Value::String(id)) = element.get_mut("id") else {
            return Err(Error::Identity);
        };
        if id.is_empty() || id.len() > 256 || id.chars().any(char::is_control) {
            return Err(Error::Identity);
        }
        let id = std::mem::take(id);
        if previous.insert(id, element).is_some() {
            return Err(Error::Identity);
        }
    }
    let mut seen = std::collections::HashSet::with_capacity(editor.elements().len());
    let mut elements = Vec::with_capacity(editor.elements().len());
    for (index, stroke) in editor.elements().iter().enumerate() {
        check(cancelled)?;
        let id = stroke.annotation_id();
        if !seen.insert(id) {
            return Err(Error::Identity);
        }
        let old = previous
            .remove(id)
            .unwrap_or_else(|| Value::Object(Map::new()));
        let (mut value, start) = element(stroke, order.take(index), old, &mut baseline, cancelled)?;
        frame::translate(&mut value, origin)?;
        if let Some(mapping) = mapping {
            mapping.apply(stroke, start, &mut value, &mut baseline, cancelled)?;
        }
        frame::write_clip(&mut value, stroke.visual_clip(), origin, mapping)?;
        elements.push(value);
    }
    otter_core::btree::put_json(&mut root, "elements", elements.into());
    otter_core::btree::put_json(&mut root, "serialCounter", editor.serial_count().into());
    frame::write_spotlight(&mut root, editor);
    let mut output = Vec::new();
    let mut sink = Cancellable {
        output: &mut output,
        cancelled,
    };
    serde_json::to_writer(&mut sink, &root).map_err(|_| {
        if cancelled() {
            Error::Cancelled
        } else {
            Error::Budget
        }
    })?;
    check(cancelled)?;
    Ok(output)
}

type Fields = Map<String, Value>;
fn prepare(
    editor: &Editor,
    original: Option<&RawValue>,
) -> Result<(Fields, Vec<Value>, order::Layers), Error> {
    let mut root = match original {
        Some(raw) if raw.get().len() <= LIMIT => {
            let Value::Object(root) = serde_json::from_str(raw.get()).map_err(|_| Error::Shape)?
            else {
                return Err(Error::Shape);
            };
            root
        }
        Some(_) => return Err(Error::Budget),
        None => Map::new(),
    };
    if editor.elements().len() > 4096 {
        return Err(Error::Budget);
    }
    let old = match root.remove("elements") {
        Some(Value::Array(elements)) if elements.len() <= 4096 => elements,
        Some(Value::Array(_)) => return Err(Error::Budget),
        Some(_) => return Err(Error::Shape),
        None => Vec::new(),
    };
    let order = order::layers(editor, old.iter());
    Ok((root, old, order))
}

// Share field cleanup and style encoding across save and projection callbacks.
fn fields(stroke: &Stroke, z: Value, old: Value) -> Result<(Fields, Fields), Error> {
    let Value::Object(mut object) = old else {
        return Err(Error::Shape);
    };
    let kind = match stroke.tool {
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
        Tool::Mosaic if stroke.effect_rect => "mosaic-rect",
        Tool::Blur if stroke.effect_rect => "blur-rect",
        Tool::Mosaic => "mosaic",
        Tool::Blur => "blur",
        Tool::MagicEraser => "magic-eraser",
        Tool::Simplify => "ui-simplify",
        _ => return Err(Error::Unsupported),
    };
    // Clear owned fields so removing fill or switching tools cannot revive old parameters; preserve unknown extensions unchanged.
    if !object.is_empty() {
        for key in [
            "x",
            "y",
            "w",
            "h",
            "points",
            "rotation",
            "sides",
            "showArrowHead",
            "text",
            "fontSize",
            "fontFamily",
            "strength",
            "solidRgb",
            "brushWidth",
            "serialArrowTip",
            "calloutTip",
            "calloutCurve",
            "leaderColor",
            "alignH",
            "alignV",
            "sourceOffset",
            "zoomTenths",
            "zoomPercent",
            "clippedType",
            "visualClip",
            "groupId",
        ] {
            object.remove(key);
        }
    }
    otter_core::btree::put_json(&mut object, "id", stroke.annotation_id().into());
    otter_core::btree::put_json(&mut object, "type", kind.into());
    if kind == "text-box" || object.contains_key("boxWidth") {
        for key in ["boxWidth", "boxHeight", "boxPadding", "bold"] {
            object.remove(key);
        }
    }
    otter_core::btree::put_json(&mut object, "zIndex", z);
    if let Some(group_id) = stroke.group_id {
        otter_core::btree::put_json(&mut object, "groupId", group_id.into());
    }
    let mut style = match object.remove("style") {
        Some(Value::Object(style)) => style,
        None => Map::new(),
        _ => return Err(Error::Shape),
    };
    for key in ["brushTip", "brushWeights", "fill"] {
        style.remove(key);
    }
    otter_core::btree::put_json(
        &mut style,
        "color",
        color(stroke.color, stroke.paint_alpha.stroke()).into(),
    );
    otter_core::btree::put_json(&mut style, "width", finite(stroke.width)?);
    otter_core::btree::put_json(&mut style, "opacity", finite(stroke.opacity)?);
    otter_core::btree::put_json(&mut style, "cornerRadius", finite(stroke.corner_radius)?);
    otter_core::btree::put_json(
        &mut style,
        "dashPattern",
        match stroke.dash {
            DashPattern::Solid => "solid",
            DashPattern::Dash => "dash-1",
            DashPattern::DashDot => "dash-2",
        }
        .into(),
    );
    if let Some(fill) = stroke.fill {
        otter_core::btree::put_json(
            &mut style,
            "fill",
            color(fill, stroke.paint_alpha.fill()).into(),
        );
    }
    Ok((object, style))
}

fn element(
    stroke: &Stroke,
    z: Value,
    old: Value,
    baseline: &mut impl FnMut(&crate::text_annotation::TextAnnotation) -> Result<f32, Error>,
    cancelled: &impl Fn() -> bool,
) -> Result<(Value, Point), Error> {
    let (mut object, mut style) = fields(stroke, z, old)?;
    if stroke.tool == Tool::Paintbrush {
        otter_core::btree::put_json(&mut style, "brushTip", "tapered".into());
        let mut weights = Vec::with_capacity(stroke.brush_weights.len());
        for &weight in &stroke.brush_weights {
            check(cancelled)?;
            weights.push(finite(weight)?);
        }
        otter_core::btree::put_json(&mut style, "brushWeights", Value::Array(weights));
    }
    let (a, b) = bounds_checked(&stroke.points, cancelled)?;
    if matches!(stroke.tool, Tool::Text | Tool::Serial) {
        mapping::write_text(&mut object, &mut style, stroke, a, b, baseline)?;
    } else if stroke.tool.spotlight()
        || stroke.tool == Tool::Magnifier
        || matches!(
            stroke.tool,
            Tool::Rectangle
                | Tool::RoundedRectangle
                | Tool::Ellipse
                | Tool::Triangle
                | Tool::Polygon
        )
    {
        write_shape(&mut object, stroke, a, b)?;
    } else {
        let effect = matches!(stroke.tool, Tool::Mosaic | Tool::Blur);
        // The validated extrema are the same ones used by rotation::center.
        let rotation = (!effect).then(|| {
            crate::rotation::Rotation::new(
                Point {
                    x: (a.x + b.x) / 2.0,
                    y: (a.y + b.y) / 2.0,
                },
                stroke.rotation,
            )
        });
        let mut points = Vec::with_capacity(stroke.points.len());
        for &point in &stroke.points {
            check(cancelled)?;
            let p = rotation.map_or(point, |r| r.apply(point));
            points.push(point_value(p)?);
        }
        otter_core::btree::put_json(&mut object, "points", Value::Array(points));
        if effect {
            write_effect(&mut object, stroke, a, b)?;
        } else if matches!(stroke.tool, Tool::MagicEraser | Tool::Simplify) {
            inpaint::write_inpaint(&mut object, stroke)?;
        } else {
            otter_core::btree::put_json(
                &mut object,
                "showArrowHead",
                (stroke.arrow || stroke.tool == Tool::Arrow).into(),
            );
        }
    }
    otter_core::btree::put_json(&mut object, "style", style.into());
    Ok((object.into(), a))
}

// Keep one copy of the shape and effect formats, not one per callback combination.
#[inline(never)]
fn write_shape(object: &mut Fields, stroke: &Stroke, a: Point, b: Point) -> Result<(), Error> {
    rect(object, a, b)?;
    if stroke.tool == Tool::Magnifier {
        let lens = stroke.lens.ok_or(Error::Shape)?;
        otter_core::btree::put_json(object, "sourceOffset", point_value(lens.offset)?);
        if lens.percent % 10 == 0 {
            otter_core::btree::put_json(object, "zoomTenths", (lens.percent / 10).into());
        } else {
            otter_core::btree::put_json(object, "zoomPercent", lens.percent.into());
        }
        let shape = match lens.shape {
            crate::editor::LensShape::Rect => None,
            crate::editor::LensShape::Rounded => Some("round"),
            crate::editor::LensShape::Ellipse => Some("ellipse"),
        };
        if let Some(shape) = shape {
            otter_core::btree::put_json(object, "shape", shape.into());
        }
    }
    otter_core::btree::put_json(object, "rotation", finite(stroke.rotation)?);
    if stroke.tool == Tool::Polygon {
        otter_core::btree::put_json(object, "sides", stroke.sides.into());
    }
    Ok(())
}

#[inline(never)]
fn write_effect(object: &mut Fields, stroke: &Stroke, a: Point, b: Point) -> Result<(), Error> {
    let pad = if stroke.effect_rect {
        0.0
    } else {
        stroke.width / 2.0
    };
    rect(
        object,
        Point {
            x: a.x - pad,
            y: a.y - pad,
        },
        Point {
            x: b.x + pad,
            y: b.y + pad,
        },
    )?;
    otter_core::btree::put_json(object, "brushWidth", finite(stroke.width)?);
    otter_core::btree::put_json(object, "rotation", finite(stroke.rotation)?);
    if let Some(Color(r, g, b)) = stroke.solid_mask {
        otter_core::btree::put_json(object, "solidRgb", json!([r, g, b]));
    } else {
        let strength = if stroke.tool == Tool::Blur {
            stroke.blur.as_ref().ok_or(Error::Shape)?.strength()
        } else {
            // Mainline reads round strength to an integer; reject rather than silently change fractional native-transformed values.
            if !stroke.effect_rect
                && (stroke.mosaic_cell < 2.0 || stroke.mosaic_cell.fract() != 0.0)
            {
                return Err(Error::Unsupported);
            }
            stroke.mosaic_cell
        };
        otter_core::btree::put_json(object, "strength", finite(strength)?);
    }
    Ok(())
}
fn point_value(p: Point) -> Result<Value, Error> {
    let mut object = Map::new();
    otter_core::btree::put_json(&mut object, "x", finite(p.x)?);
    otter_core::btree::put_json(&mut object, "y", finite(p.y)?);
    Ok(Value::Object(object))
}
fn color(Color(r, g, b): Color, alpha: f32) -> String {
    if alpha == 1.0 {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut result = String::with_capacity(7);
        result.push('#');
        for channel in [r, g, b] {
            result.push(HEX[(channel >> 4) as usize] as char);
            result.push(HEX[(channel & 15) as usize] as char);
        }
        result
    } else {
        // Use shortest-round-trip f32 decimals; never quantize independent alpha to 8 bits or fold it into overall opacity.
        format!("rgba({r},{g},{b},{alpha})")
    }
}
fn validate(value: f32) -> Result<(), Error> {
    if !value.is_finite() || value.abs() > 1_000_000.0 {
        return Err(Error::Geometry);
    }
    Ok(())
}
fn finite(value: f32) -> Result<Value, Error> {
    validate(value)?;
    Ok(value.into())
}
fn bounds_checked(
    points: &[Point],
    cancelled: &impl Fn() -> bool,
) -> Result<(Point, Point), Error> {
    let mut a = *points.first().ok_or(Error::Geometry)?;
    let mut b = a;
    for p in points {
        check(cancelled)?;
        validate(p.x)?;
        validate(p.y)?;
        a.x = a.x.min(p.x);
        a.y = a.y.min(p.y);
        b.x = b.x.max(p.x);
        b.y = b.y.max(p.y);
    }
    Ok((a, b))
}
fn rect(object: &mut Map<String, Value>, a: Point, b: Point) -> Result<(), Error> {
    if b.x < a.x || b.y < a.y {
        return Err(Error::Geometry);
    }
    for (key, value) in [("x", a.x), ("y", a.y), ("w", b.x - a.x), ("h", b.y - a.y)] {
        otter_core::btree::put_json(object, key, finite(value)?);
    }
    Ok(())
}
fn check(cancelled: &impl Fn() -> bool) -> Result<(), Error> {
    if cancelled() {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}
struct Cancellable<'a, F> {
    output: &'a mut Vec<u8>,
    cancelled: &'a F,
}
impl<F: Fn() -> bool> std::io::Write for Cancellable<'_, F> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.append(bytes)?;
        Ok(bytes.len())
    }
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.append(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl<F: Fn() -> bool> Cancellable<'_, F> {
    fn append(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if (self.cancelled)() {
            return Err(std::io::Error::other("Annotation serialization cancelled"));
        }
        if bytes.len() > LIMIT.saturating_sub(self.output.len()) {
            return Err(std::io::Error::other("Annotation output budget exceeded"));
        }
        self.output.extend_from_slice(bytes);
        Ok(())
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_vector_write_cancel_tests.rs"]
mod cancel_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_vector_write_tests.rs"]
mod tests;
