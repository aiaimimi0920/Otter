//! An editable stack and the committed composite enter and leave history together.
//! Public export snapshots intentionally have no detachable planes.
use super::*;
use crate::{
    erase_layers::Layers,
    pin_layers::{Edit, LayerError, LayerStack},
    pixels::Pixels,
};

/// The sole privacy boundary for spatial AI capture and cleanup.
pub fn is_privacy_redaction(stroke: &Stroke) -> bool {
    matches!(
        stroke.tool,
        Tool::Mosaic | Tool::Blur | Tool::MagicEraser | Tool::Simplify
    ) || stroke.solid_mask.is_some()
}

pub struct Prepared {
    source: DocumentStamp,
    candidate: Editor,
}

#[path = "editor_layer_transaction.rs"]
mod transaction;

/// Private fields bind a validated stack to its immutable composite. Holding
/// the same pixel owner prevents in-place changes while the proof exists.
pub struct RestoredPinLayers {
    stack: LayerStack,
    composite: Pixels,
}

impl RestoredPinLayers {
    pub fn compose(stack: LayerStack, stop: impl Fn() -> bool) -> Result<Self, LayerError> {
        let composite = stack.compose_ref(&stop)?;
        if stop() {
            return Err(LayerError::Cancelled);
        }
        Ok(Self { stack, composite })
    }

    pub fn composite(&self) -> &Pixels {
        &self.composite
    }
}

impl Editor {
    pub fn pin_layers(&self) -> Option<&LayerStack> {
        self.pin_layers.as_deref()
    }

    /// Selection is a view change, not a document edit. Neither selection nor
    /// layer labels/locks require rasterization or another full-size bitmap.
    pub fn edit_pin_metadata(&mut self, edit: Edit) -> Result<(), LayerError> {
        if self.draft.is_some()
            || !matches!(edit, Edit::Select(_) | Edit::Rename(_) | Edit::ToggleLock)
        {
            return Err(LayerError::Invalid);
        }
        let stack = self.pin_layers.as_mut().ok_or(LayerError::Invalid)?;
        if let Edit::Select(id) = edit {
            stack.index(id)?;
            if id != stack.selected {
                stack.selected = id;
                self.revision = self.revision.wrapping_add(1);
                self.presentation_revision = self.presentation_revision.wrapping_add(1);
            }
        } else {
            // Validate before changing history. Only a discarded branch can release points.
            let next = stack.edited(edit)?;
            let previous = std::mem::replace(stack, Box::new(next));
            self.retained_points -= self.history.record(Entry::pin_metadata(previous));
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(())
    }

    /// Display exports retain indexed painter commands, not detachable planes.
    /// Filter and reindex those commands as well as filtering the vector array.
    pub fn clean_base_snapshot(&self) -> Self {
        use scene_tree::PaintItem;
        let mut elements = Vec::new();
        let indices: Vec<_> = self
            .elements
            .iter()
            .map(|s| {
                if !is_privacy_redaction(s) {
                    return None;
                }
                elements.push(s.clone());
                Some(elements.len() - 1)
            })
            .collect();
        let mut snapshot = self.snapshot_with_elements(elements);
        snapshot.pin_layers = self.pin_layers.clone();
        snapshot.scene.frozen_paint = self.scene_paint_order().map(|mut order| {
            order.retain_mut(|item| match item {
                PaintItem::Stroke(i) => {
                    if let Some(new) = indices[*i] {
                        *i = new;
                        true
                    } else {
                        false
                    }
                }
                PaintItem::Draft => false,
                PaintItem::Raster(..) => true,
            });
            order
        });
        snapshot
    }

    pub fn session_snapshot(&self) -> Self {
        let mut snapshot = self.snapshot_with_elements(self.elements.clone());
        snapshot.pin_layers = self.pin_layers.clone();
        snapshot.scene = self.scene.clone();
        snapshot
    }

    fn pin_restore_base(&self, size: (u32, u32)) -> Result<&Pixels, EditError> {
        if self.pin_layers.is_some() || !self.history.is_empty() || self.draft.is_some() {
            return Err(EditError::InvalidPoint);
        }
        let raster = self.raster.as_ref().ok_or(EditError::InvalidPoint)?;
        if raster.size != size {
            return Err(EditError::InvalidPoint);
        }
        Ok(&raster.base)
    }

    /// Only the exact grid and storage emitted by the restore worker qualify.
    /// Independent pixel owners must use the full comparison below.
    pub fn restore_verified_pin_layers(
        &mut self,
        proof: &RestoredPinLayers,
    ) -> Result<(), EditError> {
        let base = self.pin_restore_base(proof.stack.size)?;
        if !base.same_storage(&proof.composite) {
            return Err(EditError::InvalidPoint);
        }
        self.pin_layers = Some(Box::new(proof.stack.clone()));
        Ok(())
    }

    pub fn restore_pin_layers(&mut self, stack: LayerStack) -> Result<(), EditError> {
        let expected = self.pin_restore_base(stack.size)?;
        let base = stack
            .compose(crate::blur::cancel_check(&crate::blur::NEVER_CANCEL))
            .map_err(|e| match e {
                LayerError::Budget => EditError::BudgetExceeded,
                _ => EditError::InvalidPoint,
            })?;
        if &base != expected {
            return Err(EditError::InvalidPoint);
        }
        self.pin_layers = Some(Box::new(stack));
        Ok(())
    }

    pub fn can_commit_layers(&self, plan: &Prepared) -> bool {
        self.draft.is_none()
            && plan.source.matches(self)
            && plan.candidate.elements.len() <= MAX_ELEMENTS
            && self.retained_points + plan.candidate.retained_points <= MAX_TOTAL_POINTS
    }

    pub fn commit_pin_layers(&mut self, mut plan: Prepared) -> bool {
        if !self.can_commit_layers(&plan) {
            return false;
        }
        if self.crop.is_none() && self.layers().is_some_and(|r| r.size == plan.preview().size) {
            plan.candidate.logical_size = self.logical_size;
        }
        // can_commit_layers also preflights both sides of a paired vector transfer.
        self.adopt_snapshot(self.revision(), &plan.candidate) == Ok(true)
    }

    pub fn commit_pin_transfer(
        &mut self,
        left: Prepared,
        other: &mut Self,
        right: Prepared,
    ) -> bool {
        if !self.can_commit_layers(&left) || !other.can_commit_layers(&right) {
            return false;
        }
        let pair = std::sync::Arc::new(());
        let a = self.commit_pin_layers(left);
        let b = other.commit_pin_layers(right);
        assert!(a && b, "admitted layer snapshots must remain committable");
        self.history.set_pair(pair.clone());
        other.history.set_pair(pair);
        true
    }
}

impl Prepared {
    /// Can be computed on a worker from an owned stack and a frozen document stamp.
    pub fn compose(
        source: DocumentStamp,
        stack: LayerStack,
        stop: impl Fn() -> bool,
    ) -> Result<Self, LayerError> {
        let base = stack.compose(stop)?;
        let mut candidate = Editor::with_layers(Layers {
            size: stack.size,
            base,
            annotations: None,
            annotation_size: None,
        })
        .map_err(|_| LayerError::Invalid)?;
        candidate.pin_layers = Some(Box::new(stack));
        Ok(Self { source, candidate })
    }
    pub fn preview(&self) -> &Layers {
        self.candidate.raster.as_ref().unwrap()
    }
    pub fn into_new_document(self) -> Editor {
        self.candidate
    }

    /// AI raster planes already contain the privacy effects. Reinstalling a
    /// movable blur would double-filter pixels and expose a misleading handle.
    pub fn preserving_annotations_excluding(
        mut self,
        source: &Editor,
        excluded_ids: &[String],
    ) -> Self {
        use scene_tree::SceneNodeId;
        let excluded: std::collections::HashSet<_> =
            excluded_ids.iter().map(String::as_str).collect();
        let candidate = &mut self.candidate;
        candidate.scene = source.scene.clone();
        candidate.scene.frozen_paint = None;
        candidate.serial_count = source.serial_count;
        // A cropped generation is already materialized in a new local frame.
        let offset = source.crop.map(|view| Point {
            x: -view.source.rect.x as f32,
            y: -view.source.rect.y as f32,
        });
        for (index, s) in source.elements.iter().enumerate() {
            if is_privacy_redaction(s) || excluded.contains(s.annotation_id()) {
                continue;
            }
            let mut retained = s.clone();
            if let Some(delta) = offset {
                retained.apply_valid_translation_preview(s, delta);
            }
            if !source.element_effective_visible(index) {
                candidate
                    .scene
                    .meta
                    .entry(SceneNodeId::Annotation(s.annotation_id().into()))
                    .or_default()
                    .visible = false;
            }
            candidate.retained_points += retained.points.len();
            candidate.elements.push(retained);
        }
        // Numeric raster IDs are reused by the new stack, never inherit an
        // old plane's hidden/locked state, ancestry or interleaved draw order.
        let stack = candidate.pin_layers().expect("prepared stack");
        let layers: Vec<_> = stack.layers.iter().map(|l| l.id).collect();
        candidate
            .scene
            .meta
            .retain(|id, _| !matches!(id,SceneNodeId::Layer(n) if layers.contains(n)));
        for list in candidate.scene.children.values_mut() {
            list.retain(|id| !matches!(id, SceneNodeId::Layer(_)));
        }
        candidate.reconcile_scene_tree();
        // Reconciliation appends the fresh layers as one run, then promotes
        // orphans. Move just that run before existing roots, preserving both orders.
        let roots = candidate
            .scene
            .children
            .get_mut(&SceneNodeId::Root)
            .expect("prepared layers");
        let first = roots
            .iter()
            .position(|id| matches!(id, SceneNodeId::Layer(_)))
            .expect("nonempty stack");
        roots[..first + layers.len()].rotate_left(first);
        self
    }

    pub fn preserving_annotations_from(mut self, source: &Editor) -> Self {
        self.candidate.elements = source.elements.clone();
        self.candidate.retained_points =
            self.candidate.elements.iter().map(|s| s.points.len()).sum();
        self.candidate.serial_count = source.serial_count;
        self.candidate.scene = source.scene.clone();
        self.candidate.reconcile_scene_tree();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack() -> LayerStack {
        LayerStack::from_base((1, 2), [2, 4, 6, 255].repeat(2).into(), "底图".into()).unwrap()
    }

    fn editor(size: (u32, u32), base: Pixels) -> Editor {
        Editor::with_layers(Layers {
            size,
            base,
            annotations: None,
            annotation_size: None,
        })
        .unwrap()
    }

    fn annotated() -> Editor {
        let mut editor = Prepared::compose(Editor::default().document_stamp(), stack(), || false)
            .unwrap()
            .into_new_document();
        editor.begin(Tool::Brush, Point { x: 0., y: 0. }).unwrap();
        assert!(editor.commit());
        editor
    }

    #[test]
    fn clean_base_preserves_privacy_and_remaps_frozen_paint() {
        use scene_tree::PaintItem;
        let mut e = annotated();
        for tool in [Tool::Rectangle, Tool::Mosaic, Tool::Arrow, Tool::Brush] {
            e.begin(tool, Point::default()).unwrap();
            e.extend(Point { x: 1., y: 1. }).unwrap();
            assert!(e.commit());
        }
        e.elements.last_mut().unwrap().solid_mask = Some(Color(0, 0, 0));
        let blur = crate::blur_image::BlurImage::new(1, 2, vec![0; 8].into(), 8).unwrap();
        e.begin_blur(Point::default(), blur).unwrap();
        assert!(e.commit());
        e.mirror.x = true;
        e.logical_size = Some(crate::crop_geometry::Size {
            width: 1.,
            height: 2.,
        });
        e.crop_to(crate::crop_geometry::Rect {
            x: 0.,
            y: 1.,
            width: 1.,
            height: 1.,
        })
        .unwrap();
        e.scene.frozen_paint = Some(vec![
            PaintItem::Stroke(5),
            PaintItem::Stroke(1),
            PaintItem::Stroke(2),
            PaintItem::Stroke(4),
        ]);
        let clean = e.clean_base_snapshot();
        assert_eq!(clean.elements.len(), 3);
        assert!(clean.elements.iter().all(is_privacy_redaction));
        assert!(clean.elements[2].blur.is_some());
        assert_eq!(clean.crop, e.crop);
        assert!(clean.crop.is_some());
        assert_eq!(clean.logical_size, e.logical_size);
        assert_eq!(clean.mirror, e.mirror);
        assert!(clean
            .layers()
            .unwrap()
            .base
            .same_storage(&e.layers().unwrap().base));
        assert_eq!(clean.pin_layers().unwrap().layers.len(), 1);
        assert!(matches!(
            clean.scene_paint_order().unwrap().as_slice(),
            [
                PaintItem::Stroke(2),
                PaintItem::Stroke(0),
                PaintItem::Stroke(1)
            ]
        ));
        assert_eq!(e.elements.len(), 6);
    }

    #[test]
    fn preserving_annotations_excluding_keeps_scene_and_undo_restores_pixels_and_controls() {
        use scene_tree::SceneNodeId::{Annotation, Layer, Root};
        let mut e = annotated();
        let consumed = e.elements[0].annotation_id().to_owned();
        e.select_scene_node(Root);
        for tool in [Tool::Mosaic, Tool::Brush] {
            e.begin(tool, Point::default()).unwrap();
            assert!(e.commit());
        }
        e.reconcile_scene_tree();
        let kept = Annotation(e.elements[2].annotation_id().into());
        e.toggle_scene_node_locked(&kept).unwrap();
        e.select_scene_node_modified(Annotation(consumed.clone()), false, false, &[]);
        let old = e.layers().unwrap().base.clone();
        let mut next =
            LayerStack::from_base((1, 2), [0, 0, 0, 255].repeat(2).into(), "baked".into()).unwrap();
        let mut second = next.layers[0].clone();
        second.id = 7;
        next.layers.push(second);
        let plan = Prepared::compose(e.document_stamp(), next, || false)
            .unwrap()
            .preserving_annotations_excluding(&e, std::slice::from_ref(&consumed));
        assert!(e.commit_pin_layers(plan));
        assert_eq!(e.elements.len(), 1);
        assert_eq!(e.scene.children[&Root], [Layer(1), Layer(7), kept.clone()]);
        assert!(e.node_effective_locked(&kept));
        let removed = Annotation(consumed);
        assert!(!e.scene.meta.contains_key(&removed));
        assert!(!e.scene.selected_nodes.contains(&removed));
        assert!(e.scene.children.values().all(|v| !v.contains(&removed)));
        assert_eq!(&e.layers().unwrap().base[..4], &[0, 0, 0, 255]);
        assert!(e.undo());
        assert!(e.layers().unwrap().base.same_storage(&old));
        assert_eq!(e.elements.len(), 3);
        assert!(e.scene_node_exists(&removed) && e.is_scene_node_selected(&removed));
        assert!(is_privacy_redaction(&e.elements[1]));
        assert!(e.redo());
        assert_eq!(e.elements.len(), 1);
    }

    #[test]
    fn pin_metadata_history_never_duplicates_vectors_or_charges_for_them() {
        let mut editor = annotated();
        let points = editor.elements()[0].points.as_ptr();
        let base = editor.layers().unwrap().base.clone();
        let check = |editor: &Editor, name: &str, locked: bool| {
            let layer = &editor.pin_layers().unwrap().layers[0];
            assert_eq!((layer.name.as_str(), layer.locked), (name, locked));
            assert_eq!(editor.retained_points, 1);
            assert_eq!(editor.elements()[0].points.as_ptr(), points);
            assert!(editor.layers().unwrap().base.same_storage(&base));
        };
        editor
            .edit_pin_metadata(Edit::Rename("标记".into()))
            .unwrap();
        check(&editor, "标记", false);
        editor.edit_pin_metadata(Edit::ToggleLock).unwrap();
        let revision = editor.revision();
        assert_eq!(
            editor.edit_pin_metadata(Edit::Select(99)),
            Err(LayerError::Invalid)
        );
        assert_eq!(editor.pin_layers().unwrap().selected, 1);
        assert_eq!(
            editor.edit_pin_metadata(Edit::Rename("拒绝".into())),
            Err(LayerError::Locked)
        );
        assert_eq!(editor.revision(), revision);
        check(&editor, "标记", true);
        assert!(editor.undo() && editor.undo());
        check(&editor, "底图", false);
        assert!(editor.redo() && editor.redo());
        check(&editor, "标记", true);
        editor.begin(Tool::Brush, Point { x: 0., y: 1. }).unwrap();
        assert!(editor.commit() && editor.undo());
        assert_eq!(editor.retained_points, 2);
        editor.edit_pin_metadata(Edit::ToggleLock).unwrap();
        assert!(!editor.redo());
        check(&editor, "标记", false);
    }

    #[test]
    fn pin_metadata_edit_is_available_at_the_annotation_limit() {
        let mut editor = annotated();
        editor.retained_points = MAX_TOTAL_POINTS;
        editor
            .edit_pin_metadata(Edit::Rename("背景".into()))
            .unwrap();
        assert_eq!(editor.pin_layers().unwrap().layers[0].name, "背景");
        assert!(editor.undo());
        assert_eq!(editor.pin_layers().unwrap().layers[0].name, "底图");
        assert_eq!(editor.retained_points, MAX_TOTAL_POINTS);
    }

    #[test]
    fn pin_layer_restore_proof_requires_the_original_grid_and_storage() {
        let proof = RestoredPinLayers::compose(stack(), || false).unwrap();
        let pixels = proof.composite();
        let mut copy = editor((1, 2), pixels.to_vec().into());
        let mut reshaped = editor((2, 1), pixels.clone());
        for rejected in [&mut copy, &mut reshaped] {
            assert_eq!(
                rejected.restore_verified_pin_layers(&proof),
                Err(EditError::InvalidPoint)
            );
            assert!(rejected.pin_layers().is_none());
            assert!(!rejected.undo());
        }
        // An independent owner still qualifies through the generic comparison.
        copy.restore_pin_layers(stack()).unwrap();
        let mut restored = editor((1, 2), pixels.clone());
        restored.restore_verified_pin_layers(&proof).unwrap();
        assert!(restored.layers().unwrap().base.same_storage(pixels));
        assert_eq!(restored.pin_layers().unwrap().selected, 1);
        assert!(restored.restore_verified_pin_layers(&proof).is_err());
        assert!(!restored.undo());
    }

    #[test]
    fn pin_layer_restore_cancellation_during_composition_never_issues_proof() {
        let checks = std::cell::Cell::new(0);
        let result = RestoredPinLayers::compose(stack(), || {
            checks.set(checks.get() + 1);
            checks.get() == 3
        });
        assert!(matches!(result, Err(LayerError::Cancelled)));
    }
}
