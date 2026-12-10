//! Convert baseline text baselines/sequence-circle centers into native layout boxes; platform-injected font measurement avoids guessing character widths.
use super::*;
use crate::text_annotation::TextAnnotation;
pub struct Metrics {
    pub size: Point,
    pub baseline: f32,
}
pub(super) fn append(
    editor: &mut Editor,
    element: &Value,
    kind: &str,
    measure: &mut impl FnMut(&TextAnnotation) -> Result<Metrics, Error>,
) -> Result<(), Error> {
    let serial = matches!(kind, "serial" | "serial-arrow");
    let anchor = point(element)?;
    let radius = element["style"]
        .get("cornerRadius")
        .map(number)
        .transpose()?
        .unwrap_or(14.0);
    if !(0.0..=1_000_000.0).contains(&radius) {
        return Err(Error::Style);
    }
    let font_size = element
        .get("fontSize")
        .map(number)
        .transpose()?
        .unwrap_or(if serial {
            (radius.round().clamp(8.0, 999.0) * 1.15).round().max(10.0)
        } else {
            18.0
        });
    let family = element
        .get("fontFamily")
        .and_then(Value::as_str)
        .unwrap_or("Segoe UI");
    let callout = kind == "text-callout";
    let boxed = callout || kind == "text-box";
    if !boxed
        && (element.get("boxWidth").is_some()
            || element.get("boxPadding").is_some()
            || element.get("boxHeight").is_some())
    {
        return Err(Error::Unsupported);
    }
    let geometry = if boxed {
        let mut tb = crate::text_annotation::TextBox::new(
            number(&element["boxWidth"])?,
            number(&element["boxPadding"])?,
        )
        .ok_or(Error::Geometry)?;
        if let Some(h) = element.get("boxHeight") {
            tb = tb.with_min_height(number(h)?).ok_or(Error::Geometry)?;
        }
        Some(tb)
    } else {
        None
    };
    let align_h = match element.get("alignH") {
        None => crate::text_annotation::TextAlignH::Left,
        Some(raw) => raw
            .as_str()
            .and_then(crate::text_annotation::TextAlignH::parse)
            .ok_or(Error::Style)?,
    };
    let align_v = match element.get("alignV") {
        None => crate::text_annotation::TextAlignV::Top,
        Some(raw) => raw
            .as_str()
            .and_then(crate::text_annotation::TextAlignV::parse)
            .ok_or(Error::Style)?,
    };
    let text = TextAnnotation::restored(
        element["text"].as_str().ok_or(Error::Shape)?,
        family,
        font_size,
        if boxed || kind == "serial-arrow" {
            element["bold"].as_bool().ok_or(Error::Style)?
        } else {
            serial
        },
    )
    .ok_or(Error::Style)?
    .with_geometry(geometry)
    .with_alignment(align_h, align_v);
    let text = if callout {
        let mut text = text
            .with_callout(point(&element["calloutTip"])?)
            .ok_or(Error::Geometry)?;
        if let Some(leader) = element.get("leaderColor") {
            text = text
                .with_leader_color(Some(color(leader)?))
                .ok_or(Error::Style)?;
        }
        if let Some(path) = element.get("calloutCurve") {
            let points = path
                .as_array()
                .filter(|v| !v.is_empty() && v.len() <= 128)
                .ok_or(Error::Geometry)?;
            text.with_curve(&points.iter().map(point).collect::<Result<Vec<_>, _>>()?)
                .ok_or(Error::Geometry)?
        } else {
            text
        }
    } else {
        text
    };
    let (start, size) = if serial {
        (
            Point {
                x: anchor.x,
                y: anchor.y - font_size / 2.0 - radius,
            },
            Point {
                x: radius * 2.0,
                y: radius * 2.0,
            },
        )
    } else {
        let metrics = measure(&text)?;
        if !metrics.size.x.is_finite()
            || !metrics.size.y.is_finite()
            || metrics.size.x <= 0.0
            || metrics.size.y <= 0.0
            || !metrics.baseline.is_finite()
            || metrics.baseline < 0.0
        {
            return Err(Error::Geometry);
        }
        (
            Point {
                x: anchor.x - text.padding(),
                y: anchor.y - metrics.baseline,
            },
            metrics.size,
        )
    };
    // Sequence-label cornerRadius is a circle radius, not rectangle corner rounding, and must not use ordinary shapes' 256 limit.
    editor.set_style(style_impl(&element["style"], None, false, serial)?);
    let rotation = element
        .get("rotation")
        .map(number)
        .transpose()?
        .unwrap_or(0.0);
    editor
        .append_restored_text(
            vec![
                start,
                Point {
                    x: start.x + size.x,
                    y: start.y + size.y,
                },
            ],
            rotation,
            text,
            serial,
        )
        .map_err(|_| Error::Geometry)?;
    if kind == "serial-arrow" {
        editor
            .restore_serial_tip(point(&element["serialArrowTip"])?)
            .map_err(|_| Error::Geometry)?;
    } else if element.get("serialArrowTip").is_some() {
        return Err(Error::Unsupported);
    }
    Ok(())
}
