//! Single-window geometry merge candidates; no disk writes or image/parameter/annotation-field changes.
use crate::{
    pin_geometry::PinRect,
    session_placement::{Error, Space},
    session_window::{Offset, Rect},
};
use serde_json::{json, Value};

pub struct Geometry {
    pub frame: PinRect,
    pub minified: bool,
    /// Actual physical frame after expanding the current minimized window; callers first apply drag displacement, not the initial old frame.
    /// Legacy minimized nodes without savedRect must pass None; their runtime same-frame expansion fallback must not fabricate savedRect.
    pub expanded: Option<PinRect>,
    pub normal_opacity: f32,
    pub mini_opacity: f32,
}

pub fn merge(mut original: Value, state: Geometry, space: Space) -> Result<Value, Error> {
    if ![state.normal_opacity, state.mini_opacity]
        .iter()
        .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
        || (!state.minified && state.expanded.is_some())
    {
        return Err(Error::Geometry);
    }
    let object = original.as_object_mut().ok_or(Error::Geometry)?;
    let old = rect_fields(object);
    let old_saved = object.get("savedRect").and_then(rect);
    let old_offset = object.get("cropOffset").and_then(|value| {
        Some(Offset {
            x: value.get("x")?.as_f64()?,
            y: value.get("y")?.as_f64()?,
        })
    });
    let old_expanded = old.and_then(|old| {
        crate::session_window::expanded_rect(
            old,
            object
                .get("minified")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            old_saved,
            old_offset,
        )
    });
    let current = space.logical(state.frame, old)?;
    let expanded = state
        .expanded
        .map(|frame| space.logical(frame, old_expanded))
        .transpose()?;
    for (key, value) in [
        ("x", current.x),
        ("y", current.y),
        ("w", current.w),
        ("h", current.h),
    ] {
        otter_core::btree::json_put(object, key, json!(value));
    }
    otter_core::btree::json_put(object, "minified", state.minified.into());
    otter_core::btree::json_put(object, "opacityNormal", json!(state.normal_opacity));
    otter_core::btree::json_put(object, "opacityMini", json!(state.mini_opacity));
    if let Some(expanded) = expanded {
        let offset = Offset {
            x: current.x - expanded.x,
            y: current.y - expanded.y,
        };
        if crate::session_window::expanded_rect(current, true, Some(expanded), Some(offset))
            .is_none()
        {
            return Err(Error::Geometry);
        }
        otter_core::btree::json_put(
            object,
            "savedRect",
            otter_core::json_obj_lit! {
                "x" => expanded.x,
                "y" => expanded.y,
                "w" => expanded.w,
                "h" => expanded.h,
            },
        );
        otter_core::btree::json_put(
            object,
            "cropOffset",
            otter_core::json_obj_lit! { "x" => offset.x, "y" => offset.y },
        );
    } else {
        // Legacy minimized nodes without expanded frames retain that absence; do not reuse a previous stale savedRect.
        object.remove("savedRect");
        // Even without savedRect, independent framing offsets may exist and must survive until leaving minimized mode.
        if !state.minified {
            object.remove("cropOffset");
        }
    }
    Ok(original)
}
fn rect(value: &Value) -> Option<Rect> {
    rect_fields(value.as_object()?)
}
fn rect_fields(value: &serde_json::Map<String, Value>) -> Option<Rect> {
    let rect = Rect {
        x: value.get("x")?.as_f64()?,
        y: value.get("y")?.as_f64()?,
        w: value.get("w")?.as_f64()?,
        h: value.get("h")?.as_f64()?,
    };
    rect.valid().then_some(rect)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_window_write_tests.rs"]
mod tests;
