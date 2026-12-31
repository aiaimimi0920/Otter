//! Basic session-vector import: deliver only after successful local Editor construction, without silently losing unknown types.
use crate::{
    editor::{Editor, Tool},
    stroke_style::{Color, DashPattern, PaintAlpha, StrokeStyle},
    viewport::Point,
};
use serde_json::{value::RawValue, Value};
pub struct Restored {
    pub editor: Editor,
    /// Initial restoration manifest; after active editing, read identity from Stroke::annotation_id rather than continuing to apply this index.
    pub ids: Vec<String>,
    pub serial_counter: u32,
}
#[derive(Debug, PartialEq)]
pub enum Error {
    Cancelled,
    Shape,
    Budget,
    /// The document may be valid; rebuilding an effect ran out of working resources.
    EffectBudget,
    Unsupported,
    Geometry,
    Style,
    Identity,
}

#[path = "session_vector_color.rs"]
pub mod color_value;
#[path = "session_vector_inpaint.rs"]
mod inpaint;
#[path = "session_vector_text.rs"]
pub mod text;
pub use text::Metrics as TextMetrics;
fn number(value: &Value) -> Result<f32, Error> {
    let n = value
        .as_f64()
        .filter(|n| n.is_finite() && n.abs() <= 1_000_000.0)
        .ok_or(Error::Geometry)?;
    Ok(n as f32)
}
fn point(value: &Value) -> Result<Point, Error> {
    Ok(Point {
        x: number(&value["x"])?,
        y: number(&value["y"])?,
    })
}
fn color(value: &Value) -> Result<(Color, f32), Error> {
    color_value::parse(value.as_str().ok_or(Error::Style)?).ok_or(Error::Style)
}
fn style(value: &Value, sides: Option<u64>, arrow: bool) -> Result<StrokeStyle, Error> {
    style_impl(value, sides, arrow, false)
}
fn style_impl(
    value: &Value,
    sides: Option<u64>,
    arrow: bool,
    serial: bool,
) -> Result<StrokeStyle, Error> {
    let fill = match value.get("fill") {
        None => None,
        Some(Value::String(v)) if matches!(v.as_str(), "" | "transparent" | "none") => None,
        Some(_) => Some(color(&value["fill"])?),
    };
    let dash = match value.get("dashPattern").and_then(Value::as_str) {
        None | Some("solid") => DashPattern::Solid,
        Some("dash-1") => DashPattern::Dash,
        Some("dash-2") => DashPattern::DashDot,
        _ => return Err(Error::Style),
    };
    let sides = sides.unwrap_or(6);
    if !(3..=64).contains(&sides) {
        return Err(Error::Style);
    }
    let (color, alpha) = color(&value["color"])?;
    let paint_alpha = PaintAlpha::new(alpha, fill.map_or(1.0, |v| v.1)).ok_or(Error::Style)?;
    StrokeStyle::restored(number(&value["width"])?, color)
        .ok_or(Error::Style)?
        .with_opacity(value.get("opacity").map(number).transpose()?.unwrap_or(1.0))
        .ok_or(Error::Style)?
        .with_corner_radius_value(if serial {
            0.0
        } else {
            value
                .get("cornerRadius")
                .map(number)
                .transpose()?
                .unwrap_or(0.0)
        })
        .ok_or(Error::Style)
        .map(|style| {
            style
                .with_fill(fill.map(|v| v.0))
                .with_paint_alpha(paint_alpha)
                .with_dash(dash)
                .with_sides_value(sides as u8)
                .expect("validated sides")
                .with_arrow(arrow)
        })
}

/// The entry point without platform measurement supports shapes/paths/sequence labels; ordinary text needs restore_with_text with real font measurement.
pub fn restore(raw: Option<&RawValue>) -> Result<Restored, Error> {
    restore_with_text(raw, |_| Err(Error::Unsupported))
}
pub fn restore_with_text(
    raw: Option<&RawValue>,
    measure: impl FnMut(&crate::text_annotation::TextAnnotation) -> Result<TextMetrics, Error>,
) -> Result<Restored, Error> {
    restore_with_resources(raw, measure, |_| Err(Error::Unsupported))
}
/// blur providers must compute resources from the current restored base image/coordinate box and may share equal-intensity results; no network or old-document textures.
pub fn restore_with_resources(
    raw: Option<&RawValue>,
    mut measure: impl FnMut(&crate::text_annotation::TextAnnotation) -> Result<TextMetrics, Error>,
    mut blur: impl FnMut(f32) -> Result<crate::blur_image::BlurImage, Error>,
) -> Result<Restored, Error> {
    let Some(raw) = raw else {
        return Ok(Restored {
            editor: Editor::default(),
            ids: Vec::new(),
            serial_counter: 0,
        });
    };
    if raw.get().len() > 8 * 1024 * 1024 {
        return Err(Error::Budget);
    }
    let value: Value = serde_json::from_str(raw.get()).map_err(|_| Error::Shape)?;
    let elements = value["elements"].as_array().ok_or(Error::Shape)?;
    if elements.len() > 4096 {
        return Err(Error::Budget);
    }
    let serial_counter = value["serialCounter"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(Error::Shape)?;
    let mut ordered = Vec::with_capacity(elements.len());
    let mut seen = std::collections::HashSet::new();
    for element in elements {
        let id = element["id"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control))
            .ok_or(Error::Identity)?;
        if !seen.insert(id) {
            return Err(Error::Identity);
        }
        let z = element["zIndex"]
            .as_f64()
            .filter(|v| v.is_finite() && v.abs() <= 1_000_000.0)
            .ok_or(Error::Geometry)?;
        ordered.push((z, id, element));
    }
    let mut order: Vec<u128> = ordered
        .iter()
        .enumerate()
        .map(|(i, v)| ((otter_core::sort::f64_total_key(v.0) as u128) << 64) | (i as u128))
        .collect();
    otter_core::sort::u128s(&mut order);
    let layers = order
        .iter()
        .map(|&k| ordered[k as usize].0)
        .collect::<Vec<_>>();
    let mut editor = Editor::default();
    if let Some(v) = value.get("spotlightPercent") {
        let value = v
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .ok_or(Error::Style)?;
        editor
            .restore_spotlight_percent(value)
            .map_err(|_| Error::Style)?;
    }
    if let Some(v) = value.get("spotlightBlurPx") {
        let value = v
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .ok_or(Error::Style)?;
        editor
            .restore_spotlight_blur_px(value)
            .map_err(|_| Error::Style)?;
    }
    let mut ids = Vec::with_capacity(ordered.len());
    for key in order {
        let (_, id, element) = ordered[key as usize];
        let (kind, clip) = clipped_kind(element)?;
        if (element.get("calloutTip").is_some()
            || element.get("calloutCurve").is_some()
            || element.get("leaderColor").is_some())
            && kind != "text-callout"
        {
            return Err(Error::Unsupported);
        }
        if matches!(
            kind,
            "text" | "text-box" | "text-callout" | "serial" | "serial-arrow"
        ) {
            text::append(&mut editor, element, kind, &mut measure)?;
            apply_clip(&mut editor, clip)?;
            apply_group_id(&mut editor, element)?;
            ids.push(id.to_owned());
            continue;
        }
        if matches!(kind, "magic-eraser" | "ui-simplify") {
            inpaint::append(&mut editor, element, kind)?;
            apply_clip(&mut editor, clip)?;
            apply_group_id(&mut editor, element)?;
            ids.push(id.to_owned());
            continue;
        }
        let (tool, shape) = match kind {
            "rect" => (Tool::Rectangle, true),
            "spotlight-rect" => (Tool::SpotRect, true),
            "magnifier" => (Tool::Magnifier, true),
            "spotlight-round" => (Tool::SpotRounded, true),
            "spotlight-ellipse" => (Tool::SpotEllipse, true),
            "round-rect" => (Tool::RoundedRectangle, true),
            "ellipse" => (Tool::Ellipse, true),
            "triangle" => (Tool::Triangle, true),
            "polygon" => (Tool::Polygon, true),
            "line" => (Tool::Line, false),
            "arrow" => (Tool::Arrow, false),
            "polyline" => (Tool::Polyline, false),
            "bezier" => (Tool::Bezier, false),
            "mosaic" | "mosaic-rect" | "pixelate" | "pixelate-rect" => (Tool::Mosaic, false),
            "solid" | "solid-rect" => (Tool::Mosaic, false),
            "blur" | "blur-rect" => (Tool::Blur, false),
            "brush" => (
                match element["style"].get("brushTip").and_then(Value::as_str) {
                    Some("tapered") => Tool::Paintbrush,
                    None => Tool::Brush,
                    _ => return Err(Error::Unsupported),
                },
                false,
            ),
            "highlighter" => (Tool::Highlighter, false),
            _ => return Err(Error::Unsupported),
        };
        if tool != Tool::Paintbrush
            && (element["style"].get("brushTip").is_some()
                || element["style"].get("brushWeights").is_some())
        {
            return Err(Error::Unsupported);
        }
        let weights = if tool == Tool::Paintbrush {
            match element["style"].get("brushWeights") {
                None => Vec::new(),
                Some(value) => {
                    let values = value.as_array().ok_or(Error::Shape)?;
                    if values.len() > 65_536 {
                        return Err(Error::Budget);
                    }
                    values.iter().map(number).collect::<Result<Vec<_>, _>>()?
                }
            }
        } else {
            Vec::new()
        };
        let points = if shape {
            let a = point(element)?;
            let w = number(&element["w"])?;
            let h = number(&element["h"])?;
            if w < 0.0
                || h < 0.0
                || (tool.spotlight() || tool == Tool::Magnifier) && (w == 0. || h == 0.)
            {
                return Err(Error::Geometry);
            }
            vec![
                a,
                Point {
                    x: a.x + w,
                    y: a.y + h,
                },
            ]
        } else {
            let points = element["points"].as_array().ok_or(Error::Shape)?;
            if points.is_empty() || points.len() > 65_536 {
                return Err(Error::Budget);
            }
            points.iter().map(point).collect::<Result<Vec<_>, _>>()?
        };
        let rectangular = matches!(
            kind,
            "mosaic-rect" | "pixelate-rect" | "blur-rect" | "solid-rect"
        );
        if rectangular && clip.is_some() {
            return Err(Error::Unsupported);
        }
        if rectangular && !crate::editor::effect_rect::valid(&points) {
            return Err(Error::Geometry);
        }
        let mut restored_style = style(
            &element["style"],
            element["sides"].as_u64(),
            element["showArrowHead"].as_bool().unwrap_or(false),
        )?;
        if matches!(tool, Tool::Mosaic | Tool::Blur) {
            if matches!(kind, "solid" | "solid-rect") {
                let rgb = element["solidRgb"]
                    .as_array()
                    .filter(|arr| arr.len() == 3)
                    .ok_or(Error::Style)?;
                let ch = |i: usize| {
                    rgb[i]
                        .as_u64()
                        .and_then(|v| u8::try_from(v).ok())
                        .ok_or(Error::Style)
                };
                restored_style = restored_style.with_solid_mask(Some(crate::stroke_style::Color(
                    ch(0)?,
                    ch(1)?,
                    ch(2)?,
                )));
            }
            let width = element
                .get("brushWidth")
                .map(number)
                .transpose()?
                .unwrap_or(restored_style.width())
                .max(1.0);
            let strength = element
                .get("strength")
                .map(number)
                .transpose()?
                .filter(|value| *value != 0.0)
                .unwrap_or(12.0);
            let strength = if matches!(kind, "solid" | "solid-rect") {
                12.0
            } else if rectangular {
                number(&element["strength"])?
            } else {
                strength.round().max(2.0)
            };
            restored_style = if rectangular || kind == "solid" {
                restored_style.with_width_value(number(&element["brushWidth"])?)
            } else {
                restored_style.with_width(width)
            }
            .ok_or(Error::Style)?;
            if tool == Tool::Mosaic {
                if matches!(kind, "mosaic" | "mosaic-rect") {
                    restored_style = restored_style
                        .with_mosaic_mode(crate::stroke_style::MosaicMode::PrivacyGrid);
                }
                restored_style = restored_style
                    .with_mosaic_cell_value(strength)
                    .ok_or(Error::Style)?;
            }
        }
        editor.set_style(restored_style);
        let rotation = element
            .get("rotation")
            .map(number)
            .transpose()?
            .unwrap_or(0.0);
        let result = if tool == Tool::Blur {
            let strength = element
                .get("strength")
                .map(number)
                .transpose()?
                .filter(|value| *value != 0.0)
                .unwrap_or(8.0);
            let strength = if rectangular {
                number(&element["strength"])?
            } else {
                strength
            };
            if !(1.0..=64.0).contains(&strength) {
                return Err(Error::Style);
            }
            let image = blur(strength)?;
            if image.strength() != strength {
                return Err(Error::Style);
            }
            editor.append_restored_blur(points, rotation, image)
        } else {
            editor.append_restored(tool, points, rotation, weights)
        };
        result.map_err(|error| match error {
            crate::editor::EditError::BudgetExceeded => Error::Budget,
            _ => Error::Geometry,
        })?;
        if rectangular {
            editor.restored_effect_rect().map_err(|_| Error::Geometry)?;
        }
        if tool == Tool::Magnifier {
            let zoom = match (element.get("zoomPercent"), element.get("zoomTenths")) {
                (Some(v), None) => v.as_u64(),
                (None, Some(v)) => v.as_u64().and_then(|n| n.checked_mul(10)),
                _ => None,
            }
            .and_then(|n| u16::try_from(n).ok())
            .ok_or(Error::Style)?;
            let shape = match element.get("shape").and_then(Value::as_str) {
                None | Some("rect") => crate::editor::LensShape::Rect,
                Some("round") => crate::editor::LensShape::Rounded,
                Some("ellipse") => crate::editor::LensShape::Ellipse,
                _ => return Err(Error::Style),
            };
            editor
                .restore_lens(point(&element["sourceOffset"])?, zoom, shape)
                .map_err(|_| Error::Geometry)?;
        }
        apply_clip(&mut editor, clip)?;
        apply_group_id(&mut editor, element)?;
        ids.push(id.to_owned());
    }
    Ok(Restored {
        editor: editor
            .finish_restore(serial_counter)
            .with_restored_annotation_ids(&ids)
            .and_then(|editor| editor.with_restored_annotation_layers(&layers))
            .map_err(|_| Error::Identity)?,
        ids,
        serial_counter,
    })
}

fn clipped_kind(element: &Value) -> Result<(&str, Option<crate::crop_geometry::Rect>), Error> {
    let kind = element["type"].as_str().ok_or(Error::Shape)?;
    if kind != "otter-clipped" {
        return Ok((kind, None));
    }
    let kind = element["clippedType"].as_str().ok_or(Error::Shape)?;
    let coordinates = element["visualClip"].as_array().ok_or(Error::Geometry)?;
    let [x, y, right, bottom] = coordinates.as_slice() else {
        return Err(Error::Geometry);
    };
    let get = |value: &Value| value.as_f64().ok_or(Error::Geometry);
    let (x, y) = (get(x)?, get(y)?);
    Ok((
        kind,
        Some(crate::crop_geometry::Rect {
            x,
            y,
            width: get(right)? - x,
            height: get(bottom)? - y,
        }),
    ))
}

fn apply_clip(editor: &mut Editor, clip: Option<crate::crop_geometry::Rect>) -> Result<(), Error> {
    if let Some(clip) = clip {
        editor
            .restore_visual_clip(clip)
            .map_err(|_| Error::Geometry)?;
    }
    Ok(())
}

fn apply_group_id(editor: &mut Editor, element: &Value) -> Result<(), Error> {
    if let Some(raw) = element.get("groupId") {
        let gid = raw.as_u64().filter(|&v| v > 0).ok_or(Error::Shape)?;
        editor.restore_group_id(gid).map_err(|_| Error::Shape)?;
    }
    Ok(())
}
#[cfg(test)]
#[path = "session_vector_alpha_tests.rs"]
mod alpha_tests;
#[cfg(test)]
#[path = "session_vector_path_tests.rs"]
mod path_tests;
#[cfg(test)]
#[path = "session_vectors_tests.rs"]
mod tests;
