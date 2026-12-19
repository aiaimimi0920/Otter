//! A display snapshot retains visible draw commands, never an editable layer stack.
use super::*;
use crate::{
    layer_raster::{LayerError, Plane},
    pin_layers::LayerStack,
};

#[derive(Clone, Debug)]
pub enum PaintItem {
    Raster(Plane, u8, (u32, u32)),
    Stroke(usize),
    Draft,
}

impl Editor {
    /// Only a detached transaction candidate may be modified before composition succeeds.
    pub(crate) fn order_scene_stack(
        &mut self,
        stack: LayerStack,
    ) -> Result<&LayerStack, LayerError> {
        stack.validate()?;
        self.pin_layers = Some(Box::new(stack));
        self.reconcile_scene_tree();
        let order = self.back_to_front_layer_ids();
        let stack = self.pin_layers.as_deref_mut().ok_or(LayerError::Invalid)?;
        if order.len() != stack.layers.len() {
            return Err(LayerError::Invalid);
        }
        // IDs are unique and bounded by MAX_LAYERS. Consume the permutation
        // directly, with no moves or rank searches for an already ordered stack.
        for (i, id) in order.into_iter().enumerate() {
            let rest = &mut stack.layers[i..];
            if rest[0].id != id {
                let at = rest
                    .iter()
                    .position(|l| l.id == id)
                    .ok_or(LayerError::Invalid)?;
                rest.swap(0, at);
            }
        }
        Ok(stack)
    }

    /// The flat fast path needs no additional allocations, uploads or history.
    pub fn scene_paint_order(&self) -> Option<Vec<PaintItem>> {
        if let Some(order) = &self.scene.frozen_paint {
            return Some(order.clone());
        }
        let raster = self.layers()?;
        if raster.annotations.is_some() || self.scene.meta.is_empty() {
            return None;
        }
        let source = self.pin_layers();
        let single = source.is_none_or(|s| s.layers.len() == 1);
        let base_id = SceneNodeId::Layer(source.map_or(1, |s| s.layers[0].id));
        if single
            && !self.scene.preview
            && !self.scene.ordered
            && self.scene.children.get(&SceneNodeId::Root)?.first() == Some(&base_id)
            && self.node_own_visible(&base_id)
        {
            return None;
        }
        let fallback;
        let stack = match source {
            Some(stack) => stack,
            None => {
                fallback =
                    LayerStack::from_base(raster.size, raster.base.clone(), "base".into()).ok()?;
                &fallback
            }
        };
        let indices: HashMap<_, _> = self
            .elements
            .iter()
            .enumerate()
            .map(|(i, s)| (s.annotation_id(), i))
            .collect();
        let parent = self.draft().map(|_| self.active_mount_parent());
        let mut pending = vec![(&SceneNodeId::Root, false)];
        let mut result = Vec::new();
        let mut saw_vector = false;
        let mut mixed = self.scene.preview;
        let mut raster_index = 0;
        while let Some((id, draft)) = pending.pop() {
            if draft {
                saw_vector = true;
                result.push(PaintItem::Draft);
                continue;
            }
            if !self.node_own_visible(id) {
                mixed = true;
                continue;
            }
            match id {
                SceneNodeId::Root => {}
                SceneNodeId::Layer(id) => {
                    let layer = stack.layers.iter().find(|l| l.id == *id)?;
                    mixed |=
                        saw_vector || stack.layers.get(raster_index).is_none_or(|l| l.id != *id);
                    raster_index += 1;
                    let size = self
                        .scene
                        .preview_sizes
                        .get(id)
                        .copied()
                        .unwrap_or(layer.size);
                    result.push(PaintItem::Raster(layer.plane(), layer.opacity, size));
                }
                SceneNodeId::Annotation(aid) => {
                    if let Some(&i) = indices.get(aid.as_str()) {
                        saw_vector = true;
                        result.push(PaintItem::Stroke(i));
                    }
                }
            }
            if parent.as_ref() == Some(id) {
                pending.push((id, true));
            }
            if let Some(children) = self.scene.children.get(id) {
                pending.extend(children.iter().rev().map(|n| (n, false)));
            }
        }
        (mixed || (saw_vector && (!single || self.scene.ordered))).then_some(result)
    }

    /// Called only on detached preview editors; the committed base is deliberately untouched.
    pub fn preview_planes(
        &mut self,
        mut stack: LayerStack,
        nodes: &[SceneNodeId],
        alpha: f32,
    ) -> Result<(), LayerError> {
        stack.validate()?;
        self.pin_layers = Some(Box::new(stack.clone()));
        self.reconcile_scene_tree();
        let affected = |id: &SceneNodeId| nodes.iter().any(|root| self.scene.is_ancestor(root, id));
        for layer in &mut stack.layers {
            if affected(&SceneNodeId::Layer(layer.id)) {
                layer.opacity = (layer.opacity as f32 * alpha).round() as u8;
            }
        }
        for stroke in &mut self.elements {
            if affected(&SceneNodeId::Annotation(stroke.annotation_id().into())) {
                stroke.opacity *= alpha;
            }
        }
        self.pin_layers = Some(Box::new(stack));
        self.scene.preview = true;
        Ok(())
    }
}
