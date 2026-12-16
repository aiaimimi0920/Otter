//! Godot-preorder SceneTree merge target resolution and in-place merged-layer replacement.
use super::*;
use crate::{
    layer_raster::{LayerError, Plane},
    pin_layers::{Layer, LayerStack, MAX_LAYERS},
};

impl Editor {
    fn visible_preorder_nodes(&self) -> Vec<SceneNodeId> {
        let mut out = Vec::new();
        let mut pending = vec![&SceneNodeId::Root];
        while let Some(id) = pending.pop() {
            if !self.node_own_visible(id) {
                continue;
            }
            if *id != SceneNodeId::Root {
                out.push(id.clone());
            }
            if let Some(kids) = self.scene.children.get(id) {
                pending.extend(kids.iter().rev());
            }
        }
        out
    }

    pub fn can_merge_all_scene(&mut self, base: &str) -> bool {
        let Ok(stack) = self.scene_stack(base) else {
            return false;
        };
        self.reconcile_scene_tree();
        let base_node = stack.layers.first().map(|l| SceneNodeId::Layer(l.id));
        if self.scene.root_locked
            || self
                .scene
                .meta
                .keys()
                .any(|n| Some(n) != base_node.as_ref() && self.node_effective_locked(n))
        {
            return false;
        }
        let non_trivial = stack.layers.len() > 1
            || !self.elements.is_empty()
            || stack
                .layers
                .first()
                .is_some_and(|l| l.offset != (0, 0) || l.size != stack.size || l.opacity != 255);
        non_trivial && !self.visible_preorder_nodes().is_empty()
    }

    pub fn can_merge_scene(&mut self, nodes: &[SceneNodeId], base: &str) -> bool {
        if nodes.contains(&SceneNodeId::Root) {
            return self.can_merge_all_scene(base);
        }
        self.resolve_merge_targets(nodes, base).is_ok()
    }

    /// Resolves `nodes` into an unlocked, visible Godot-preorder merge list (>= 2 nodes, or
    /// delegating single leaf nodes to their immediate underlying neighbor / layer in painter order).
    pub fn resolve_merge_targets(
        &mut self,
        nodes: &[SceneNodeId],
        base: &str,
    ) -> Result<Vec<SceneNodeId>, LayerError> {
        let stack = self.scene_stack(base)?;
        let base_node = stack.layers.first().map(|l| SceneNodeId::Layer(l.id));
        if nodes.contains(&SceneNodeId::Root) {
            if !self.can_merge_all_scene(base) {
                return Err(LayerError::Boundary);
            }
            return Ok(self.visible_preorder_nodes());
        }
        if nodes.is_empty()
            || nodes
                .iter()
                .any(|n| !self.node_effective_visible(n) || self.node_effective_locked(n))
        {
            return Err(LayerError::Invalid);
        }
        let raw_subset = self.scene_subset(nodes)?;
        if raw_subset.iter().any(|n| self.node_effective_locked(n)) {
            return Err(LayerError::Locked);
        }
        let visible_order = self.visible_preorder_nodes();
        let subset_set: HashSet<_> = raw_subset.into_iter().collect();
        let subset: Vec<SceneNodeId> = visible_order
            .iter()
            .filter(|n| subset_set.contains(*n))
            .cloned()
            .collect();
        if subset.is_empty() {
            return Err(LayerError::Empty);
        }
        if subset.len() >= 2 {
            return Ok(subset);
        }

        // Single visible leaf node: pair with its underlying visible raster layer (for a raster
        // layer) or its immediately preceding node in Godot painter order (for a leaf annotation).
        let only = &subset[0];
        let pos = visible_order
            .iter()
            .position(|n| n == only)
            .ok_or(LayerError::Stale)?;
        if pos == 0 {
            return Err(LayerError::Boundary);
        }
        let expanded: Vec<SceneNodeId> = match only {
            SceneNodeId::Layer(_) => {
                let prev_layer_pos = visible_order[..pos]
                    .iter()
                    .rposition(|n| matches!(n, SceneNodeId::Layer(_)))
                    .ok_or(LayerError::Boundary)?;
                let prev_layer = &visible_order[prev_layer_pos];
                visible_order[prev_layer_pos..=pos]
                    .iter()
                    .filter(|n| *n == only || self.scene.is_ancestor(prev_layer, n))
                    .cloned()
                    .collect()
            }
            SceneNodeId::Annotation(_) => vec![visible_order[pos - 1].clone(), only.clone()],
            SceneNodeId::Root => return Err(LayerError::Invalid),
        };
        if expanded.len() < 2 {
            return Err(LayerError::Boundary);
        }
        if self.scene.root_locked
            || expanded
                .iter()
                .any(|n| Some(n) != base_node.as_ref() && self.node_effective_locked(n))
        {
            return Err(LayerError::Locked);
        }
        Ok(expanded)
    }

    /// Captures a standalone `LayerClipboardPayload` containing strictly `exact_nodes` (without
    /// automatically pulling in unselected children that survived outside `exact_nodes`).
    pub fn capture_exact_merge_payload(
        &mut self,
        exact_nodes: &[SceneNodeId],
        base: &str,
    ) -> Result<LayerClipboardPayload, LayerError> {
        let stack = self.scene_stack(base)?;
        let base_node = stack.layers.first().map(|l| SceneNodeId::Layer(l.id));
        self.reconcile_scene_tree();
        if exact_nodes.is_empty() {
            return Err(LayerError::Empty);
        }
        let included: HashSet<_> = exact_nodes.iter().collect();
        if self.scene.root_locked
            || included
                .iter()
                .any(|n| Some(*n) != base_node.as_ref() && self.node_effective_locked(n))
        {
            return Err(LayerError::Locked);
        }
        let layers = stack
            .layers
            .into_iter()
            .filter(|l| included.contains(&SceneNodeId::Layer(l.id)))
            .collect();
        let strokes = self
            .elements
            .iter()
            .filter(|s| included.contains(&SceneNodeId::Annotation(s.annotation_id().to_owned())))
            .cloned()
            .collect();
        let tree = exact_nodes
            .iter()
            .map(|id| {
                let mut meta = self.scene.meta.get(id).cloned().unwrap_or_default();
                let mut parent = meta.parent.clone();
                while parent != SceneNodeId::Root && !included.contains(&parent) {
                    parent = self
                        .scene
                        .meta
                        .get(&parent)
                        .map(|m| m.parent.clone())
                        .unwrap_or(SceneNodeId::Root);
                }
                meta.parent = parent;
                (id.clone(), meta)
            })
            .collect();
        Ok(LayerClipboardPayload::from_parts(
            stack.size, layers, strokes, tree,
        ))
    }

    /// Replaces `target_nodes` in-place with one merged raster `Layer`, preserving surviving
    /// children and exact Godot Z-order.
    pub fn replace_merged_scene(
        &mut self,
        target_nodes: &[SceneNodeId],
        base: &str,
        merged_label: &str,
        plane: Plane,
    ) -> Result<LayerStack, LayerError> {
        let mut stack = self.scene_stack(base)?;
        let base_node = stack.layers.first().map(|l| SceneNodeId::Layer(l.id));
        let was_base_locked = stack.layers.first().is_some_and(|l| l.locked);
        self.reconcile_scene_tree();
        if target_nodes.is_empty() {
            return Err(LayerError::Empty);
        }
        let target_set: HashSet<SceneNodeId> = target_nodes.iter().cloned().collect();
        if self.scene.root_locked
            || target_set
                .iter()
                .any(|n| Some(n) != base_node.as_ref() && self.node_effective_locked(n))
        {
            return Err(LayerError::Locked);
        }
        let removed_layers = stack
            .layers
            .iter()
            .filter(|l| target_set.contains(&SceneNodeId::Layer(l.id)))
            .count();
        if stack.layers.len() - removed_layers + 1 > MAX_LAYERS {
            return Err(LayerError::Budget);
        }

        let base_first_id = stack.layers.first().map(|l| l.id);
        let merged_name = if target_nodes
            .first()
            .is_some_and(|n| Some(n) == base_first_id.map(SceneNodeId::Layer).as_ref())
        {
            stack.layers[0].name.clone()
        } else {
            target_nodes
                .iter()
                .rev()
                .find_map(|n| match n {
                    SceneNodeId::Layer(lid) => stack
                        .layers
                        .iter()
                        .find(|l| l.id == *lid)
                        .map(|l| l.name.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| merged_label.to_owned())
        };

        // Anchor the merged layer at the highest unmerged-parent root of the frontmost merged node
        // unless the first merged node is an ancestor of surviving unmerged siblings (e.g. Base layer
        // merging with its first child while keeping later child annotations on top).
        let first_has_surviving_kids = target_nodes.first().is_some_and(|first| {
            self.scene
                .children
                .get(first)
                .is_some_and(|kids| kids.iter().any(|k| !target_set.contains(k)))
        });
        let mut anchor_root = if first_has_surviving_kids {
            target_nodes[0].clone()
        } else {
            target_nodes.last().unwrap().clone()
        };
        while let Some(meta) = self.scene.meta.get(&anchor_root) {
            if meta.parent != SceneNodeId::Root && target_set.contains(&meta.parent) {
                anchor_root = meta.parent.clone();
            } else {
                break;
            }
        }
        let dst_parent = self
            .scene
            .meta
            .get(&anchor_root)
            .map(|m| m.parent.clone())
            .filter(|p| !target_set.contains(p))
            .unwrap_or(SceneNodeId::Root);
        let slot = self
            .scene
            .children
            .get(&dst_parent)
            .and_then(|list| list.iter().position(|n| *n == anchor_root))
            .unwrap_or(0);

        // Collect any surviving direct children of merged nodes in preorder so they stay mounted
        // onto the merged layer without losing visibility or Z-order.
        let mut surviving_children = Vec::new();
        for node in target_nodes {
            if let Some(kids) = self.scene.children.get(node) {
                for kid in kids {
                    if !target_set.contains(kid) && !surviving_children.contains(kid) {
                        surviving_children.push(kid.clone());
                    }
                }
            }
        }

        let new_id = stack
            .layers
            .iter()
            .map(|l| l.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(LayerError::Invalid)?;
        stack
            .layers
            .retain(|l| !target_set.contains(&SceneNodeId::Layer(l.id)));
        self.elements.retain(|s| {
            !target_set.contains(&SceneNodeId::Annotation(s.annotation_id().to_owned()))
        });

        let merges_base =
            base_first_id.is_some_and(|id| target_set.contains(&SceneNodeId::Layer(id)));
        let keep_full_canvas = merges_base || (stack.layers.is_empty() && self.elements.is_empty());
        let final_plane = if keep_full_canvas {
            plane
        } else {
            plane.clone().trimmed().unwrap_or(plane)
        };
        let mut merged_layer = Layer::new(new_id, merged_name, final_plane);
        merged_layer.locked = merges_base && was_base_locked;
        stack.layers.push(merged_layer);
        stack.selected = new_id;

        let new_node = SceneNodeId::Layer(new_id);
        for dead in &target_set {
            self.scene.children.remove(dead);
            self.scene.meta.remove(dead);
        }
        for list in self.scene.children.values_mut() {
            list.retain(|n| !target_set.contains(n));
        }
        let siblings = self.scene.children.entry(dst_parent.clone()).or_default();
        let insert_at = slot.min(siblings.len());
        siblings.insert(insert_at, new_node.clone());
        self.scene.meta.insert(
            new_node.clone(),
            NodeMeta {
                parent: dst_parent,
                visible: true,
                locked: merges_base && was_base_locked,
                expanded: true,
            },
        );
        for child in surviving_children {
            if let Some(m) = self.scene.meta.get_mut(&child) {
                m.parent = new_node.clone();
            }
            self.scene.insert_child_back(new_node.clone(), child);
        }

        self.scene.ordered = true;
        self.scene.focus_only(new_node);

        let ordered_aids = self.back_to_front_annotation_ids();
        let mut by_id: HashMap<String, _> = self
            .elements
            .drain(..)
            .map(|s| (s.annotation_id().to_owned(), s))
            .collect();
        for aid in ordered_aids {
            if let Some(stroke) = by_id.remove(&aid) {
                self.elements.push(stroke);
            }
        }
        for (_, leftover) in by_id {
            self.elements.push(leftover);
        }
        stack.validate()?;
        Ok(stack)
    }
}
