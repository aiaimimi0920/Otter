//! Prepare on a detached editor; adopt raster, vectors and scene in a single history entry.
use super::*;
use crate::{editor::scene_tree::SceneNodeId, viewport::Point};

impl Prepared {
    /// Only a new, history-free host created from this exact composite may be paired.
    pub fn bind_new_window(mut self, host: &Editor) -> Result<Self, LayerError> {
        let base = host
            .pin_restore_base(self.preview().size)
            .map_err(|_| LayerError::Stale)?;
        if !base.same_storage(&self.preview().base) || !host.elements.is_empty() {
            return Err(LayerError::Stale);
        }
        self.source = host.document_stamp();
        Ok(self)
    }
    pub fn scene(
        source: DocumentStamp,
        mut candidate: Editor,
        stack: LayerStack,
        stop: impl Fn() -> bool,
    ) -> Result<Self, LayerError> {
        let stack = candidate.order_scene_stack(stack)?;
        let base = stack.compose(&stop)?;
        if stop() {
            return Err(LayerError::Cancelled);
        }
        candidate.raster = Some(Layers {
            size: stack.size,
            base,
            annotations: None,
            annotation_size: None,
        });
        candidate.pin_layers = Some(Box::new(stack));
        candidate.retained_points = candidate.elements.iter().map(|s| s.points.len()).sum();
        candidate.reconcile_scene_tree();
        Ok(Self { source, candidate })
    }

    pub fn batch(
        source: DocumentStamp,
        mut candidate: Editor,
        ids: &[u64],
        edit: Edit,
        base: &str,
        stop: impl Fn() -> bool,
    ) -> Result<Self, LayerError> {
        let stack = candidate.transform_scene(ids, edit, base, false)?;
        Self::scene(source, candidate, stack, stop)
    }
}

impl Editor {
    pub fn preview_transform(
        &mut self,
        edit: Edit,
        base: &str,
        alpha: f32,
    ) -> Result<(), LayerError> {
        let ids = self.selected_unlocked_layer_ids();
        let nodes = self.selected_scene_nodes();
        let stack = self.transform_scene(&ids, edit, base, true)?;
        self.preview_planes(stack, &nodes, alpha)
    }

    fn transform_scene(
        &mut self,
        ids: &[u64],
        edit: Edit,
        base: &str,
        preview: bool,
    ) -> Result<LayerStack, LayerError> {
        let candidate = self;
        let mut stack = candidate.scene_stack(base)?;
        if !matches!(
            edit,
            Edit::Move(..) | Edit::Opacity(_) | Edit::Scale(_) | Edit::Rotate90
        ) {
            return Err(LayerError::Invalid);
        }
        if ids.is_empty() || candidate.selected_unlocked_layer_ids() != ids {
            return Err(LayerError::Stale);
        }
        let primary = stack.selected;
        let reference = if ids.contains(&primary) {
            primary
        } else {
            *ids.last().unwrap()
        };
        let layer = &stack.layers[stack.index(reference)?];
        let pivot = Point {
            x: layer.offset.0 as f32 + layer.size.0 as f32 * 0.5,
            y: layer.offset.1 as f32 + layer.size.1 as f32 * 0.5,
        };
        let opacity = layer.opacity;
        for &id in ids {
            stack.selected = id;
            // A scale drag can cross hundreds of percentages. Upload the immutable
            // source once and resize only the destination rectangle until release.
            if let (true, Edit::Scale(pct)) = (preview, &edit) {
                let i = stack.index(id)?;
                let (size, offset) = stack.layers[i].plane().transformed_grid(false, *pct)?;
                candidate.scene.preview_sizes.insert(id, size);
                stack.layers[i].offset = offset;
                continue;
            }
            stack = stack.edited(edit.clone())?;
        }
        stack.selected = primary;
        let indices = candidate.selected_subtree_element_indices();
        for index in indices {
            let stroke = &mut candidate.elements[index];
            match edit {
                Edit::Move(x, y) => stroke
                    .update_translation_preview(
                        &stroke.clone(),
                        Point {
                            x: x as f32,
                            y: y as f32,
                        },
                    )
                    .map_err(|_| LayerError::Invalid)?,
                Edit::Opacity(v) => {
                    stroke.opacity =
                        (stroke.opacity + (v as f32 - opacity as f32) / 255.).clamp(0.05, 1.)
                }
                Edit::Scale(pct) => {
                    let scale = pct as f32 / 100.;
                    stroke
                        .update_resize_preview(
                            &stroke.clone(),
                            Point { x: scale, y: scale },
                            None,
                            Some(pivot),
                        )
                        .map_err(|_| LayerError::Invalid)?;
                }
                Edit::Rotate90 => stroke
                    .update_rotation_preview(&stroke.clone(), pivot, 90.)
                    .map_err(|_| LayerError::Invalid)?,
                _ => return Err(LayerError::Invalid),
            }
        }
        Ok(stack)
    }
}

impl Editor {
    /// A link refresh is not a user edit. Do not consume undo slots or discard redo.
    pub fn refresh_link_plane(&mut self, plan: Prepared, id: u64) -> bool {
        if self.draft.is_some()
            || !plan.source.matches(self)
            || !self.scene_node_exists(&SceneNodeId::Layer(id))
        {
            return false;
        }
        self.raster = plan.candidate.raster;
        self.pin_layers = plan.candidate.pin_layers;
        self.revision = self.revision.wrapping_add(1);
        true
    }
}
