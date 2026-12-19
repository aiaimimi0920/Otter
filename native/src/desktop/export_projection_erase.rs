//! Adapt historical erasure to the original eraser one bounded stroke at a time, without copying full edit/history or touching shared source pixels.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

struct History<'a> {
    strokes: Option<&'a RawValue>,
}
otter_core::impl_json_object! {
    for History<'a> (allow_unknown) {
        def "contentEraseStrokes" => strokes: Option<&'a RawValue>,
    }
}
fn strokes<'de: 'a, 'a, D: serde::Deserializer<'de>>(
    decoder: D,
) -> std::result::Result<Vec<&'a RawValue>, D::Error> {
    crate::session_document::bounded::<D, &'a RawValue, 4096>(decoder)
}
struct Stroke<'a> {
    width: Option<&'a RawValue>,
    points: Vec<&'a RawValue>,
}
otter_core::impl_json_object! {
    for Stroke<'a> (allow_unknown) {
        def "width" => width: Option<&'a RawValue>,
        req "points" => points: Vec<&'a RawValue> [with points],
    }
}
fn points<'de: 'a, 'a, D: serde::Deserializer<'de>>(
    decoder: D,
) -> std::result::Result<Vec<&'a RawValue>, D::Error> {
    crate::session_document::bounded::<D, &'a RawValue, 65_536>(decoder)
}
struct Coordinate {
    x: f64,
    y: f64,
}
otter_core::impl_json_object! {
    for Coordinate (allow_unknown) {
        req "x" => x: f64,
        req "y" => y: f64,
    }
}

impl Target<'_> {
    pub(in crate::desktop) fn erase(
        &self,
        image: &Image,
        geometry: &mut source_resolution::Frame,
        crop: Option<crate::crop_geometry::Rect>,
        mut mapping: Option<crate::image_projection::Sampling>,
        cancel: &AtomicBool,
    ) -> Result<Image> {
        let Some(raw) = self.edit_state else {
            return Ok(image.clone());
        };
        let history: History<'_> = serde_json::from_str(raw.get()).map_err(|_| invalid())?;
        let Some(raw) = history.strokes.filter(|raw| raw.get() != "null") else {
            return Ok(image.clone());
        };
        let history =
            strokes(&mut serde_json::Deserializer::from_str(raw.get())).map_err(|_| invalid())?;
        let mut total = 0usize;
        let mut output = image.clone();
        for raw in history {
            if cancel.load(Ordering::Acquire) {
                return Err(Error::new(
                    windows::Win32::Foundation::E_ABORT,
                    "Projection erase cancelled",
                ));
            }
            let stroke: Stroke<'_> = serde_json::from_str(raw.get()).map_err(|_| invalid())?;
            total = total
                .checked_add(stroke.points.len())
                .filter(|count| *count <= 65_536)
                .ok_or_else(invalid)?;
            if stroke.points.is_empty() {
                continue;
            }
            // Retain x/y for only one stroke; unknown extensions, images, and other history remain borrowed.
            let _lease = crate::pixels::reserve(stroke.points.len() * 1024).ok_or_else(|| {
                Error::new(
                    windows::Win32::Foundation::E_OUTOFMEMORY,
                    "Projection erase parse budget exhausted",
                )
            })?;
            let mut points = Vec::new();
            points.try_reserve_exact(stroke.points.len()).map_err(|_| {
                Error::new(
                    windows::Win32::Foundation::E_OUTOFMEMORY,
                    "Cannot allocate projection erase points",
                )
            })?;
            for raw in stroke.points {
                if cancel.load(Ordering::Acquire) {
                    return Err(Error::new(
                        windows::Win32::Foundation::E_ABORT,
                        "Projection erase cancelled",
                    ));
                }
                let point: Coordinate = serde_json::from_str(raw.get()).map_err(|_| invalid())?;
                points.push(otter_core::json_obj_lit! { "x" => point.x, "y" => point.y });
            }
            let width = stroke
                .width
                .map(|raw| serde_json::from_str::<f64>(raw.get()))
                .transpose()
                .map_err(|_| invalid())?;
            let edit = otter_core::json_obj_lit! {
                "contentEraseStrokes" => serde_json::Value::Array(vec![
                    otter_core::json_obj_lit! {
                        "width" => width,
                        "points" => serde_json::Value::Array(points),
                    }
                ]),
            };
            output = if let Some(mapping) = mapping.as_mut() {
                source_resolution::source_erase::prepare_mapped(
                    &output, geometry, crop, &edit, mapping, cancel,
                )?
            } else {
                source_resolution::source_erase::prepare(&output, geometry, crop, &edit, cancel)?
            };
            drop(edit);
        }
        Ok(output)
    }
}
