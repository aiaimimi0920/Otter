//! Document-generation evidence for asynchronous read results; retain identity rather than raw pointers, preventing false matches from address reuse.
use super::{CropView, Editor, MirrorState};
use std::sync::{Arc, Weak};

#[derive(Clone)]
pub struct DocumentStamp {
    identity: Arc<()>,
    revision: u64,
    presentation_revision: u64,
    overlay_revision: u64,
    crop: Option<CropView>,
    mirror: MirrorState,
    raster_base: Option<Weak<otter_core::pixels::Storage>>,
    pin_layers_len: Option<usize>,
}

impl Editor {
    pub fn document_stamp(&self) -> DocumentStamp {
        DocumentStamp {
            identity: self.identity.clone(),
            revision: self.revision,
            presentation_revision: self.presentation_revision,
            overlay_revision: self.overlay_revision,
            crop: self.crop,
            mirror: self.mirror,
            raster_base: self.raster.as_ref().map(|r| r.base.downgrade()),
            pin_layers_len: self.pin_layers.as_ref().map(|s| s.layers.len()),
        }
    }
}

impl DocumentStamp {
    pub fn same_version(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.identity, &other.identity) && self.revision == other.revision
    }
    /// Presentation history still invalidates ordinary asynchronous evidence, but movement, opacity, and outer frames are not OCR-source edits.
    pub fn matches_content(&self, editor: &Editor) -> bool {
        self.same_document(editor)
            && self.revision.wrapping_sub(self.presentation_revision)
                == editor.revision.wrapping_sub(editor.presentation_revision)
    }
    /// Static recognition reads the base image, not ordinary overlaid drawing.
    /// Crop, raster edits, and sampling/privacy effects still change this stamp.
    pub fn matches_recognition_source(&self, editor: &Editor) -> bool {
        self.same_document(editor)
            && self
                .revision
                .wrapping_sub(self.presentation_revision)
                .wrapping_sub(self.overlay_revision)
                == editor
                    .revision
                    .wrapping_sub(editor.presentation_revision)
                    .wrapping_sub(editor.overlay_revision)
    }
    /// Spatial geometry for geometry-only redaction line snapping: vector overlays and privacy
    /// effect rects (Mosaic/Blur/Solid Redact) do not shift remaining text coordinates, while
    /// document replacement, crop/reframe, flip/mirror, raster mutations, and layer edits do.
    pub fn matches_snap_geometry(&self, editor: &Editor) -> bool {
        self.same_document(editor)
            && self.crop == editor.crop
            && self.mirror == editor.mirror
            && self.pin_layers_len == editor.pin_layers.as_ref().map(|s| s.layers.len())
            && match (&self.raster_base, &editor.raster) {
                (None, None) => true,
                (Some(prev), Some(curr)) => curr.base.matches_weak(prev),
                _ => false,
            }
    }
    pub fn same_document(&self, editor: &Editor) -> bool {
        Arc::ptr_eq(&self.identity, &editor.identity)
    }
    // Validate committed state only; specific hosts must still reject active gestures, cancellation, or destroyed windows.
    pub fn matches(&self, editor: &Editor) -> bool {
        self.same_document(editor) && self.revision == editor.revision
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Tool;
    use otter_core::{crop_geometry::Rect, viewport::Point};

    #[test]
    fn snap_geometry_survives_sequential_mosaics_but_invalidates_on_crop_or_mirror() {
        let mut editor = Editor::default();
        editor.logical_size = Some(otter_core::crop_geometry::Size {
            width: 100.0,
            height: 100.0,
        });
        let stamp = editor.document_stamp();
        // First mosaic stroke invalidates copyable OCR text (matches_recognition_source == false)
        // while keeping geometry-only snap coordinates valid for subsequent redactions.
        editor
            .begin(Tool::Mosaic, Point { x: 10.0, y: 10.0 })
            .unwrap();
        editor.mark_effect_rect().unwrap();
        editor
            .snap_effect_rect(Point { x: 10.0, y: 10.0 }, Point { x: 80.0, y: 24.0 })
            .unwrap();
        assert!(editor.commit());
        assert!(!stamp.matches_recognition_source(&editor));
        assert!(stamp.matches_snap_geometry(&editor));

        // Second mosaic stroke also keeps snap geometry valid.
        editor
            .begin(Tool::Mosaic, Point { x: 10.0, y: 30.0 })
            .unwrap();
        editor.mark_effect_rect().unwrap();
        editor
            .snap_effect_rect(Point { x: 10.0, y: 30.0 }, Point { x: 80.0, y: 44.0 })
            .unwrap();
        assert!(editor.commit());
        assert!(stamp.matches_snap_geometry(&editor));

        // Cropping changes spatial coordinates and must invalidate snap geometry.
        editor
            .crop_to(Rect {
                x: 5.0,
                y: 5.0,
                width: 60.0,
                height: 40.0,
            })
            .unwrap();
        assert!(!stamp.matches_snap_geometry(&editor));
    }
}
