//! Obtain OCR geometry from this pin only. Missing geometry leaves manual drawing active.
use super::Canvas;
pub(in crate::desktop) use crate::annotation_input::redaction_snap::{Gesture, SnapGeometry};
use crate::{unit_attachment_store::Store, viewport::Point};

pub(in crate::desktop) fn store_geometry(store: &Store) -> Option<SnapGeometry> {
    store
        .items()
        .iter()
        .find(|i| {
            i.attachment.plugin() == crate::extension_visual::OCR
                && i.attachment.type_id() == crate::extension_visual::OCR_RESULT
                && i.attachment.schema() == "1"
        })
        .and_then(|item| item.attachment.payload())
        .and_then(SnapGeometry::from_payload)
}

pub(super) fn begin(c: &mut Canvas, point: Point, geometry: Option<&SnapGeometry>) {
    let (Some(start), Some(frame)) = (c.image_point(point, false), c.annotation_bounds()) else {
        return;
    };
    c.redaction_snap = Gesture::begin(&mut c.editor, geometry, frame, start);
}
