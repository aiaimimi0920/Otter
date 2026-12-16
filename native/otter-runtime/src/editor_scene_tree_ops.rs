//! Undoable Godot-style SceneTree mutations: 3-zone drag reorder/reparent, cascading lock/visibility, flat row projection, and subtree group selection.
use super::{default_tool_label, DropZone, FlatSceneRow, SceneNodeId, SceneRowKind, SceneState};
use crate::{
    edit_history::{Annotations, Entry},
    editor::{EditError, Editor},
    pin_layers::{Edit as LayerEdit, LayerError},
};
use std::collections::HashMap;

impl Editor {
    pub fn flatten_scene_rows(&mut self, root_label: &str, base_label: &str) -> Vec<FlatSceneRow> {
        self.reconcile_scene_tree();
        let active = self.active_scene_node();
        let root_kids = self
            .scene
            .children
            .get(&SceneNodeId::Root)
            .cloned()
            .unwrap_or_default();
        let mut out = vec![FlatSceneRow {
            id: SceneNodeId::Root,
            parent: None,
            depth: 0,
            ancestor_pipes: 0,
            is_last_sibling: true,
            has_children: !root_kids.is_empty(),
            child_count: root_kids.len(),
            expanded: self.scene.root_expanded,
            visible: true,
            effective_visible: true,
            locked: self.scene.root_locked,
            effective_locked: self.scene.root_locked,
            selected: self.is_scene_node_selected(&SceneNodeId::Root),
            primary_selected: active == SceneNodeId::Root,
            link_color: None,
            is_link_target: false,
            label: root_label.to_owned(),
            kind: SceneRowKind::PinRoot,
        }];
        if self.scene.root_expanded {
            self.append_scene_children(
                &root_kids,
                SceneNodeId::Root,
                1,
                0,
                true,
                self.scene.root_locked,
                &active,
                base_label,
                &mut out,
            );
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn append_scene_children(
        &self,
        siblings: &[SceneNodeId],
        parent: SceneNodeId,
        depth: usize,
        ancestor_pipes: u16,
        parent_vis: bool,
        parent_lock: bool,
        active: &SceneNodeId,
        base_label: &str,
        out: &mut Vec<FlatSceneRow>,
    ) {
        for (idx, id) in siblings.iter().enumerate() {
            let kids = self.scene.children.get(id).cloned().unwrap_or_default();
            let expanded = self.scene.meta.get(id).is_none_or(|m| m.expanded);
            let own_vis = self.node_own_visible(id);
            let own_lock = self.node_own_locked(id);
            let eff_vis = parent_vis && own_vis;
            let eff_lock = self.scene.root_locked || own_lock;
            let (label, kind) = self.describe_scene_node(id, base_label);
            out.push(FlatSceneRow {
                id: id.clone(),
                parent: Some(parent.clone()),
                depth,
                ancestor_pipes,
                is_last_sibling: idx + 1 == siblings.len(),
                has_children: !kids.is_empty(),
                child_count: kids.len(),
                expanded,
                visible: own_vis,
                effective_visible: eff_vis,
                locked: own_lock,
                effective_locked: eff_lock,
                selected: self.is_scene_node_selected(id),
                primary_selected: id == active,
                link_color: None,
                is_link_target: false,
                label,
                kind,
            });
            if expanded && !kids.is_empty() {
                self.append_scene_children(
                    &kids,
                    id.clone(),
                    depth + 1,
                    if idx + 1 < siblings.len() && depth < 16 {
                        ancestor_pipes | (1 << depth)
                    } else {
                        ancestor_pipes
                    },
                    eff_vis,
                    parent_lock,
                    active,
                    base_label,
                    out,
                );
            }
        }
    }

    fn describe_scene_node(&self, id: &SceneNodeId, base_label: &str) -> (String, SceneRowKind) {
        match id {
            SceneNodeId::Root => (base_label.to_owned(), SceneRowKind::PinRoot),
            SceneNodeId::Layer(lid) => {
                let name = self
                    .pin_layers
                    .as_deref()
                    .and_then(|s| s.layers.iter().find(|l| l.id == *lid))
                    .map(|l| l.name.clone())
                    .unwrap_or_else(|| base_label.to_owned());
                (name, SceneRowKind::RasterLayer)
            }
            SceneNodeId::Annotation(aid) => {
                if let Some(stroke) = self.elements.iter().find(|s| s.annotation_id() == aid) {
                    (
                        default_tool_label(stroke),
                        SceneRowKind::Annotation(stroke.tool),
                    )
                } else {
                    (
                        "Node".into(),
                        SceneRowKind::Annotation(crate::editor::Tool::Select),
                    )
                }
            }
        }
    }

    pub fn select_scene_node(&mut self, id: SceneNodeId) -> bool {
        self.select_scene_node_modified(id, false, false, &[])
    }

    pub fn toggle_scene_expanded(&mut self, id: &SceneNodeId) -> bool {
        self.reconcile_scene_tree();
        if *id == SceneNodeId::Root {
            self.scene.root_expanded = !self.scene.root_expanded;
            return true;
        }
        if let Some(meta) = self.scene.meta.get_mut(id) {
            meta.expanded = !meta.expanded;
            return true;
        }
        false
    }

    pub fn toggle_scene_node_visible(&mut self, id: &SceneNodeId) -> Result<bool, LayerError> {
        if self.draft.is_some() || *id == SceneNodeId::Root {
            return Ok(false);
        }
        self.reconcile_scene_tree();
        match id {
            SceneNodeId::Root => Ok(false),
            SceneNodeId::Layer(_) => Err(LayerError::Invalid), // Handled by raster compose worker when pin_layers exist
            SceneNodeId::Annotation(_) => {
                if !self.scene.meta.contains_key(id) {
                    return Ok(false);
                }
                let previous = self.scene.clone();
                if let Some(meta) = self.scene.meta.get_mut(id) {
                    meta.visible = !meta.visible;
                }
                self.record_scene_only_history(previous);
                Ok(true)
            }
        }
    }

    pub fn toggle_scene_node_locked(&mut self, id: &SceneNodeId) -> Result<bool, LayerError> {
        if self.draft.is_some() {
            return Ok(false);
        }
        self.reconcile_scene_tree();
        match id {
            SceneNodeId::Root => {
                let previous = self.scene.clone();
                self.scene.root_locked = !self.scene.root_locked;
                self.record_scene_only_history(previous);
                Ok(true)
            }
            SceneNodeId::Layer(lid) if self.pin_layers.is_some() => {
                let _ = self.edit_pin_metadata(LayerEdit::Select(*lid));
                self.edit_pin_metadata(LayerEdit::ToggleLock)?;
                Ok(true)
            }
            SceneNodeId::Layer(_) | SceneNodeId::Annotation(_) => {
                if !self.scene.meta.contains_key(id) {
                    return Ok(false);
                }
                let previous = self.scene.clone();
                if let Some(meta) = self.scene.meta.get_mut(id) {
                    meta.locked = !meta.locked;
                }
                self.record_scene_only_history(previous);
                Ok(true)
            }
        }
    }

    fn record_scene_only_history(&mut self, previous: SceneState) {
        self.retained_points -= self.history.record(Entry::scene(previous));
        self.revision = self.revision.wrapping_add(1);
        self.presentation_revision = self.presentation_revision.wrapping_add(1);
    }

    /// 3-zone Godot SceneTree drag-and-drop: updates parent mounting AND real painter Z-order.
    pub fn move_scene_node(
        &mut self,
        source: &SceneNodeId,
        target: &SceneNodeId,
        zone: DropZone,
    ) -> Result<bool, EditError> {
        if self.draft.is_some() || *source == SceneNodeId::Root || source == target {
            return Ok(false);
        }
        self.reconcile_scene_tree();
        if !self.scene_node_exists(source)
            || !self.scene_node_exists(target)
            || self.node_effective_locked(source)
            || self.scene.is_ancestor(source, target)
        {
            return Ok(false);
        }

        let prev_scene = self.scene.clone();
        let prev_elements = self.elements.clone();
        let prev_serial = self.serial_count;

        let effective_zone = if *target == SceneNodeId::Root {
            DropZone::Inside
        } else {
            zone
        };

        self.scene.remove_from_parent(source);
        match effective_zone {
            DropZone::Inside => {
                if let Some(m) = self.scene.meta.get_mut(source) {
                    m.parent = target.clone();
                }
                if *target == SceneNodeId::Root {
                    self.scene.root_expanded = true;
                } else if let Some(tm) = self.scene.meta.get_mut(target) {
                    tm.expanded = true;
                }
                self.scene.insert_child_back(target.clone(), source.clone());
            }
            DropZone::Before | DropZone::After => {
                let dst_parent = self
                    .scene
                    .meta
                    .get(target)
                    .map(|m| m.parent.clone())
                    .unwrap_or(SceneNodeId::Root);
                if let Some(m) = self.scene.meta.get_mut(source) {
                    m.parent = dst_parent.clone();
                }
                let siblings = self.scene.children.entry(dst_parent).or_default();
                let pos = siblings.iter().position(|n| n == target).unwrap_or(0);
                let insert_at = if effective_zone == DropZone::Before {
                    pos
                } else {
                    (pos + 1).min(siblings.len())
                };
                siblings.insert(insert_at, source.clone());
            }
        }
        self.scene.ordered = true;
        self.scene.focus_only(source.clone());

        // Reorder committed elements in back-to-front painter traversal matching the tree.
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

        let new_points: usize = self.elements.iter().map(|s| s.points.len()).sum();
        if self
            .retained_points
            .checked_add(new_points)
            .is_none_or(|n| n > crate::editor::MAX_TOTAL_POINTS)
        {
            self.elements = prev_elements;
            self.scene = prev_scene;
            return Err(EditError::BudgetExceeded);
        }
        let entry = Entry::annotations(Annotations {
            elements: prev_elements,
            serial: prev_serial,
        })
        .with_scene(prev_scene);
        self.retained_points += new_points;
        self.retained_points -= self.history.record(entry);
        self.revision = self.revision.wrapping_add(1);
        self.presentation_revision = self.presentation_revision.wrapping_add(1);
        Ok(true)
    }

    pub fn back_to_front_layer_ids(&self) -> Vec<u64> {
        let mut out = Vec::new();
        self.collect_layers_back_to_front(&SceneNodeId::Root, &mut out);
        out
    }

    fn collect_layers_back_to_front(&self, node: &SceneNodeId, out: &mut Vec<u64>) {
        if let SceneNodeId::Layer(lid) = node {
            out.push(*lid);
        }
        if let Some(kids) = self.scene.children.get(node) {
            for child in kids {
                self.collect_layers_back_to_front(child, out);
            }
        }
    }

    pub(super) fn back_to_front_annotation_ids(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_annotations_back_to_front(&SceneNodeId::Root, &mut out);
        out
    }

    fn collect_annotations_back_to_front(&self, node: &SceneNodeId, out: &mut Vec<String>) {
        if let SceneNodeId::Annotation(aid) = node {
            out.push(aid.clone());
        }
        if let Some(kids) = self.scene.children.get(node) {
            for child in kids {
                self.collect_annotations_back_to_front(child, out);
            }
        }
    }

    /// Collects sorted `elements` indices belonging to `root` and all its unlocked visible descendants for group transform.
    pub fn subtree_element_indices(&mut self, root: &SceneNodeId) -> Vec<usize> {
        self.reconcile_scene_tree();
        if self.node_effective_locked(root) || !self.node_effective_visible(root) {
            return Vec::new();
        }
        let mut ids = std::collections::HashSet::new();
        self.collect_unlocked_visible_subtree_aids(root, &mut ids);
        self.elements
            .iter()
            .enumerate()
            .filter_map(|(i, s)| ids.contains(s.annotation_id()).then_some(i))
            .collect()
    }

    pub(super) fn collect_unlocked_visible_subtree_aids(
        &self,
        node: &SceneNodeId,
        out: &mut std::collections::HashSet<String>,
    ) {
        if !self.node_own_visible(node) {
            return;
        }
        if let SceneNodeId::Annotation(aid) = node {
            if !self.node_own_locked(node) {
                out.insert(aid.clone());
            }
        }
        if let Some(kids) = self.scene.children.get(node) {
            for child in kids {
                self.collect_unlocked_visible_subtree_aids(child, out);
            }
        }
    }

    /// Collects all `elements` indices in `target`'s subtree (regardless of visibility) for atomic subtree deletion.
    pub fn all_subtree_element_indices(&mut self, target: &SceneNodeId) -> Vec<usize> {
        self.reconcile_scene_tree();
        let mut ids = std::collections::HashSet::new();
        self.collect_all_subtree_aids(target, &mut ids);
        self.elements
            .iter()
            .enumerate()
            .filter_map(|(i, s)| ids.contains(s.annotation_id()).then_some(i))
            .collect()
    }

    fn collect_all_subtree_aids(
        &self,
        node: &SceneNodeId,
        out: &mut std::collections::HashSet<String>,
    ) {
        if let SceneNodeId::Annotation(aid) = node {
            out.insert(aid.clone());
        }
        if let Some(kids) = self.scene.children.get(node) {
            for child in kids {
                self.collect_all_subtree_aids(child, out);
            }
        }
    }

    pub fn delete_annotation_subtree(&mut self, target: &SceneNodeId) -> bool {
        if self.draft.is_some()
            || !matches!(target, SceneNodeId::Annotation(_))
            || self.node_effective_locked(target)
        {
            return false;
        }
        let indices = self.all_subtree_element_indices(target);
        if indices.is_empty() {
            return false;
        }
        let next_sel = self
            .scene
            .meta
            .get(target)
            .map(|m| m.parent.clone())
            .unwrap_or(SceneNodeId::Root);
        let prev_scene = self.scene.clone();
        let prev_elements = self.elements.clone();
        let prev_serial = self.serial_count;

        let remove_set: std::collections::HashSet<usize> = indices.into_iter().collect();
        let mut idx = 0usize;
        self.elements.retain(|_| {
            let keep = !remove_set.contains(&idx);
            idx += 1;
            keep
        });
        self.scene.focus_only(next_sel);
        self.reconcile_scene_tree();

        let new_points: usize = self.elements.iter().map(|s| s.points.len()).sum();
        let entry = Entry::annotations(Annotations {
            elements: prev_elements,
            serial: prev_serial,
        })
        .with_scene(prev_scene);
        self.retained_points += new_points;
        self.retained_points -= self.history.record(entry);
        self.revision = self.revision.wrapping_add(1);
        self.presentation_revision = self.presentation_revision.wrapping_add(1);
        true
    }

    pub fn delete_layer_child_annotations(&mut self, layer_id: u64) -> bool {
        let indices = self.all_subtree_element_indices(&SceneNodeId::Layer(layer_id));
        if indices.is_empty() || self.draft.is_some() {
            return false;
        }
        let prev_scene = self.scene.clone();
        let prev_elements = self.elements.clone();
        let prev_serial = self.serial_count;
        let remove_set: std::collections::HashSet<usize> = indices.into_iter().collect();
        let mut idx = 0usize;
        self.elements.retain(|_| {
            let keep = !remove_set.contains(&idx);
            idx += 1;
            keep
        });
        self.reconcile_scene_tree();
        let new_points: usize = self.elements.iter().map(|s| s.points.len()).sum();
        let entry = Entry::annotations(Annotations {
            elements: prev_elements,
            serial: prev_serial,
        })
        .with_scene(prev_scene);
        self.retained_points += new_points;
        self.retained_points -= self.history.record(entry);
        self.revision = self.revision.wrapping_add(1);
        self.presentation_revision = self.presentation_revision.wrapping_add(1);
        true
    }
}

#[cfg(test)]
#[path = "editor_scene_tree_tests.rs"]
mod tests;
