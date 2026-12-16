//! Committed-content snapshots share pixels and isolate vectors, history, drafts, and document identity.
use super::*;

impl Editor {
    /// Bind a display-only snapshot to its pixels without replacing existing raster edits.
    pub fn duplicate_snapshot_with_fallback_base(
        &self,
        base: crate::erase_layers::Layers,
    ) -> Result<Self, EditError> {
        if self.raster.is_none() && !base.valid() {
            return Err(EditError::InvalidPoint);
        }
        let mut snapshot = self.duplicate_snapshot()?;
        if snapshot.raster.is_none() {
            snapshot.raster = Some(base);
        }
        Ok(snapshot)
    }
    /// A pasted document owns fresh annotation identities and no source undo history.
    pub fn duplicate_snapshot(&self) -> Result<Self, EditError> {
        let mut snapshot = self.export_snapshot();
        // A duplicate is editable: frozen commands refer to the old stroke indices.
        snapshot.scene = Default::default();
        for stroke in &mut snapshot.elements {
            stroke.annotation_id = annotation_id::AnnotationId::new()?;
        }
        Ok(snapshot)
    }
    /// Export candidates replace effect resources independently; discard local snapshots on failure without active-history/revision writes.
    pub fn export_snapshot_with_blurs<E>(
        &self,
        mut prepare: impl FnMut(
            &crate::blur_image::BlurImage,
        ) -> Result<crate::blur_image::BlurImage, E>,
    ) -> Result<Self, E> {
        self.export_snapshot_with_blur_strokes(|stroke| prepare(stroke.blur.as_ref().unwrap()))
    }
    /// Prepare local effects by stable annotation identity; closures read original strokes only, replacing within independent snapshots.
    pub fn export_snapshot_with_blur_strokes<E>(
        &self,
        mut prepare: impl FnMut(&Stroke) -> Result<crate::blur_image::BlurImage, E>,
    ) -> Result<Self, E> {
        let mut snapshot = self.export_snapshot();
        for stroke in &mut snapshot.elements {
            if stroke.blur.is_some() {
                stroke.blur = Some(prepare(stroke)?);
            }
        }
        Ok(snapshot)
    }
    /// Bind current displayed bases while temporarily editing Art overlays; preserve original documents and exclude old raster contents.
    pub fn export_overlay_with_base(
        &self,
        base: crate::erase_layers::Layers,
        measure: impl FnMut(&crate::text_annotation::TextAnnotation) -> Result<Point, EditError>,
    ) -> Result<Self, EditError> {
        if !base.valid() {
            return Err(EditError::InvalidPoint);
        }
        let mut snapshot = self.export_overlay_for_size(base.size, measure)?;
        snapshot.raster = Some(base);
        Ok(snapshot)
    }
    /// Art display uses only vector/crop overlays; generated results supply bases, excluding old raster history.
    pub fn export_overlay_snapshot(&self) -> Self {
        let mut snapshot = self.export_snapshot();
        snapshot.raster = None;
        snapshot.scene.frozen_paint = None;
        snapshot.mirror = MirrorState::default();
        snapshot.spotlight.blur_image = None;
        snapshot
    }
    /// Collaboration basis removes shareable vectors only; preserve materialized rasters, crops, and logical geometry unchanged.
    pub fn export_without_annotations(&self) -> Self {
        let mut snapshot = self.snapshot_with_elements(Vec::new());
        snapshot.scene.frozen_paint = None;
        snapshot
    }
    /// Export copies committed visible annotations only, without drafts, redo branches, or image pixels.
    pub fn export_snapshot(&self) -> Self {
        let visible = self
            .elements
            .iter()
            .enumerate()
            .filter(|(index, _)| self.element_effective_visible(*index))
            .map(|(_, stroke)| stroke.clone())
            .collect();
        let mut snapshot = self.snapshot_with_elements(visible);
        if self.scene.frozen_paint.is_none() {
            if let Some(mut order) = self.scene_paint_order() {
                let mut visible_index = vec![0; self.elements.len()];
                let mut next = 0;
                for (i, index) in visible_index.iter_mut().enumerate() {
                    if self.element_effective_visible(i) {
                        *index = next;
                        next += 1;
                    }
                }
                for entry in &mut order {
                    if let scene_tree::PaintItem::Stroke(i) = entry {
                        *i = visible_index[*i];
                    }
                }
                order.retain(|item| !matches!(item, scene_tree::PaintItem::Draft));
                snapshot.scene.frozen_paint = Some(order);
            }
        }
        snapshot
    }
    // Annotation-free basis must not copy all strokes just to discard them; both snapshot types share other model state.
    pub(super) fn snapshot_with_elements(&self, elements: Vec<Stroke>) -> Self {
        let retained_points = elements.iter().map(|stroke| stroke.points.len()).sum();
        Self {
            style: self.style,
            identity: std::sync::Arc::default(),
            revision: self.revision,
            presentation_revision: self.presentation_revision,
            overlay_revision: self.overlay_revision,
            serial_count: self.serial_count,
            spotlight: self.spotlight.clone(),
            history: History::default(),
            elements,
            retained_points,
            draft: None,
            draft_motion: None,
            draft_brush_highlighter: false,
            raster: self.raster.clone(),
            pin_layers: None,
            crop: self.crop,
            logical_size: self.logical_size,
            mirror: self.mirror,
            pending_pin: None,
            scene: self.scene.clone(),
        }
    }
}
