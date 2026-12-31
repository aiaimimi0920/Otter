//! Bind a geometry-only line gesture to the current brush draft.
use super::{redaction_snap::SnapGeometry, Canvas};
pub(in crate::desktop) use crate::annotation_input::highlighter_snap::Gesture;
use crate::viewport::Point;

pub(super) fn begin(c: &mut Canvas, point: Point, geometry: Option<&SnapGeometry>) -> bool {
    let (Some(start), Some(geom), Some(frame)) =
        (c.image_point(point, false), geometry, c.annotation_bounds())
    else {
        return false;
    };
    let Some(draft) = c.editor.draft() else {
        return false;
    };
    if let Some(g) = Gesture::from_geometry(geom, frame, start, draft.width) {
        c.highlighter_snap = Some(g);
        return true;
    }
    false
}
