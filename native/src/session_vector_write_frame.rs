//! Write visible-frame coordinates and matching view metadata; undo only import translation, without rescaling, clipping outside annotations, or changing screen position.
use super::*;
use crate::{crop_geometry::Rect, editor::CropView};

pub struct Visible {
    pub annotations: Vec<u8>,
    /// Window wrappers must match this logical visible frame; do not mix in old window dimensions directly.
    pub frame: Option<Rect>,
    pub crop: Option<CropView>,
}

pub fn encode_visible(
    editor: &Editor,
    original: Option<&RawValue>,
    baseline: impl FnMut(&crate::text_annotation::TextAnnotation) -> Result<f32, Error>,
) -> Result<Visible, Error> {
    let frame = editor.visible_frame();
    let origin = match frame {
        Some(frame) => {
            if ![frame.x, frame.y, frame.width, frame.height]
                .iter()
                .all(|value| value.is_finite() && value.abs() <= 1_000_000.0)
                || frame.width <= 0.0
                || frame.height <= 0.0
            {
                return Err(Error::Geometry);
            }
            Point {
                x: frame.x as f32,
                y: frame.y as f32,
            }
        }
        None => Point::default(),
    };
    Ok(Visible {
        annotations: encode_origin(editor, original, origin, baseline)?,
        frame,
        crop: editor.crop_view(),
    })
}

pub(super) fn write_spotlight(root: &mut Map<String, Value>, editor: &Editor) {
    let has_spot = editor.elements().iter().any(|s| s.tool.spotlight());
    if has_spot || editor.spotlight_percent() != 60 {
        root.insert("spotlightPercent".into(), json!(editor.spotlight_percent()));
    } else {
        root.remove("spotlightPercent");
    }
    if editor.spotlight_blur_px() > 0 {
        root.insert("spotlightBlurPx".into(), json!(editor.spotlight_blur_px()));
    } else {
        root.remove("spotlightBlurPx");
    }
}

pub(super) fn write_clip(
    element: &mut Value,
    clip: Option<Rect>,
    origin: Point,
    mapping: Option<Mapping>,
) -> Result<(), Error> {
    let Some(clip) = clip else { return Ok(()) };
    let (scale, offset) = mapping.map_or((1., Point::default()), Mapping::components);
    let axis = |v: f64, origin: f32, offset: f32| {
        (v - f64::from(origin)) * f64::from(scale) + f64::from(offset)
    };
    let bounds = [
        axis(clip.x, origin.x, offset.x),
        axis(clip.y, origin.y, offset.y),
        axis(clip.x + clip.width, origin.x, offset.x),
        axis(clip.y + clip.height, origin.y, offset.y),
    ];
    if bounds
        .iter()
        .any(|v| !v.is_finite() || v.abs() > 4_000_000.)
        || bounds[0] >= bounds[2]
        || bounds[1] >= bounds[3]
    {
        return Err(Error::Geometry);
    }
    // An older reader must reject the unknown type rather than silently show
    // pixels previously hidden by a materialized crop.
    let kind = std::mem::replace(&mut element["type"], "otter-clipped".into());
    element["clippedType"] = kind;
    element["visualClip"] = json!(bounds);
    Ok(())
}

pub(super) fn translate(element: &mut Value, origin: Point) -> Result<(), Error> {
    if origin == Point::default() {
        return Ok(());
    }
    let object = element.as_object_mut().ok_or(Error::Shape)?;
    // Process only coordinates just encoded, without recursively translating same-named keys in unknown extension fields.
    coordinate(object, "x", origin.x)?;
    coordinate(object, "y", origin.y)?;
    if let Some(tip) = object.get_mut("calloutTip") {
        let p = tip.as_object_mut().ok_or(Error::Shape)?;
        coordinate(p, "x", origin.x)?;
        coordinate(p, "y", origin.y)?;
    }
    for key in ["points", "calloutCurve"] {
        let Some(points) = object.get_mut(key) else {
            continue;
        };
        for point in points.as_array_mut().ok_or(Error::Shape)? {
            let point = point.as_object_mut().ok_or(Error::Shape)?;
            coordinate(point, "x", origin.x)?;
            coordinate(point, "y", origin.y)?;
        }
    }
    Ok(())
}
fn coordinate(object: &mut Map<String, Value>, key: &str, offset: f32) -> Result<(), Error> {
    if let Some(value) = object.get_mut(key) {
        let number = value.as_f64().ok_or(Error::Geometry)? as f32;
        *value = finite(number - offset)?;
    }
    Ok(())
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_vector_write_frame_tests.rs"]
mod tests;
