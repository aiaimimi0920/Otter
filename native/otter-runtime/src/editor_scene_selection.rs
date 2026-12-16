//! Selection is ordered independently of paint order. The range origin may be toggled off.
use super::*;
use crate::pin_layers::Edit;

impl SceneState {
    pub(super) fn focus_only(&mut self, id: SceneNodeId) {
        self.paste_parent = None;
        self.selected_nodes = vec![id.clone()];
        self.selected = Some(id.clone());
        self.selection_anchor = Some(id);
    }

    pub(super) fn reconcile_selection(&mut self, valid: &HashSet<SceneNodeId>) {
        self.selected_nodes.retain(|n| valid.contains(n));
        self.paste_parent = self.paste_parent.take().filter(|n| valid.contains(n));
        if self
            .selected
            .as_ref()
            .is_none_or(|n| !self.selected_nodes.contains(n))
        {
            self.selected = self.selected_nodes.last().cloned();
        }
        if self
            .selection_anchor
            .as_ref()
            .is_some_and(|n| !valid.contains(n))
        {
            self.selection_anchor = self.selected.clone();
        }
    }
}

impl Editor {
    pub fn paste_parent(&self) -> SceneNodeId {
        self.scene
            .paste_parent
            .clone()
            .filter(|n| self.scene_node_exists(n))
            .unwrap_or(SceneNodeId::Root)
    }

    pub fn selected_scene_nodes(&self) -> Vec<SceneNodeId> {
        if self.scene.selected_nodes.is_empty() {
            vec![self.active_scene_node()]
        } else {
            self.scene.selected_nodes.clone()
        }
    }

    pub fn is_scene_node_selected(&self, id: &SceneNodeId) -> bool {
        if self.scene.selected_nodes.is_empty() {
            self.active_scene_node() == *id
        } else {
            self.scene.selected_nodes.contains(id)
        }
    }

    pub fn select_scene_node_modified(
        &mut self,
        id: SceneNodeId,
        ctrl: bool,
        shift: bool,
        visible_order: &[SceneNodeId],
    ) -> bool {
        self.reconcile_scene_tree();
        if !self.scene_node_exists(&id) || self.draft.is_some() {
            return false;
        }
        let old = self.selected_scene_nodes();
        let active = self.active_scene_node();
        let mut next = vec![id.clone()];
        if shift {
            let anchor = self
                .scene
                .selection_anchor
                .get_or_insert_with(|| active.clone());
            let pos = |key: &SceneNodeId| visible_order.iter().position(|n| n == key);
            if let (Some(a), Some(b)) = (pos(anchor), pos(&id)) {
                let mut seen = HashSet::new();
                next = visible_order[a.min(b)..=a.max(b)]
                    .iter()
                    .filter(|n| {
                        (**n == SceneNodeId::Root || self.scene.meta.contains_key(*n))
                            && seen.insert(*n)
                    })
                    .cloned()
                    .collect();
            }
        } else {
            self.scene.selection_anchor = Some(id.clone());
            if ctrl {
                next = old.clone();
                if let Some(i) = next.iter().position(|n| *n == id) {
                    if next.len() > 1 {
                        next.remove(i);
                    }
                } else {
                    next.push(id.clone());
                }
            }
        }
        if next.len() > 1 {
            next.retain(|n| *n != SceneNodeId::Root);
        }
        let focus = if next.contains(&id) {
            id
        } else {
            next.last().unwrap().clone()
        };
        let changed = next != old || focus != active;
        self.scene.selected_nodes = next;
        self.scene.selected = Some(focus.clone());
        self.scene.paste_parent = Some(focus.clone());
        if let SceneNodeId::Layer(lid) = focus {
            if self.pin_layers.as_ref().is_some_and(|s| s.selected != lid) {
                self.edit_pin_metadata(Edit::Select(lid))
                    .expect("validated layer");
                return true;
            }
        }
        if changed {
            self.presentation_revision = self.presentation_revision.wrapping_add(1);
        }
        changed
    }

    pub fn selected_subtree_element_indices(&mut self) -> Vec<usize> {
        self.reconcile_scene_tree();
        let mut ids = HashSet::new();
        for n in self.selected_scene_nodes() {
            if !self.node_effective_locked(&n) && self.node_effective_visible(&n) {
                self.collect_unlocked_visible_subtree_aids(&n, &mut ids);
            }
        }
        self.elements
            .iter()
            .enumerate()
            .filter_map(|(i, s)| ids.contains(s.annotation_id()).then_some(i))
            .collect()
    }

    pub fn selected_unlocked_layer_ids(&mut self) -> Vec<u64> {
        self.reconcile_scene_tree();
        self.selected_layer_ids_for_display()
    }

    pub fn selected_layer_ids_for_display(&self) -> Vec<u64> {
        let eligible = |id| {
            let n = SceneNodeId::Layer(id);
            self.is_scene_node_selected(&n)
                && self.node_effective_visible(&n)
                && !self.node_effective_locked(&n)
        };
        match self.pin_layers() {
            Some(s) => s
                .layers
                .iter()
                .filter_map(|l| eligible(l.id).then_some(l.id))
                .collect(),
            None if self.raster.is_some() && eligible(1) => vec![1],
            None => Vec::new(),
        }
    }
}
