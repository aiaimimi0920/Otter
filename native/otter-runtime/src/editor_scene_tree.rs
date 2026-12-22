//! Godot-style single-root Pin SceneTree state: Root (`钉图`) owns raster layers and annotations in a unified parent-child hierarchy.
use super::{Editor, Stroke, Tool};
use std::collections::{HashMap, HashSet};

#[path = "editor_scene_merge.rs"]
mod merge;
#[path = "editor_scene_tree_ops.rs"]
mod ops;
#[path = "editor_scene_paint.rs"]
mod paint;
pub use paint::PaintItem;
#[path = "editor_scene_payload.rs"]
mod payload;
#[path = "editor_scene_selection.rs"]
mod selection;
pub use payload::LayerClipboardPayload;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SceneNodeId {
    Root,
    Layer(u64),
    Annotation(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropZone {
    Before,
    Inside,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneRowKind {
    PinRoot,
    RasterLayer,
    Annotation(Tool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatSceneRow {
    pub id: SceneNodeId,
    pub parent: Option<SceneNodeId>,
    pub depth: usize,
    pub is_last_sibling: bool,
    pub ancestor_pipes: u16,
    pub has_children: bool,
    pub child_count: usize,
    pub expanded: bool,
    pub visible: bool,
    pub effective_visible: bool,
    pub locked: bool,
    pub effective_locked: bool,
    pub selected: bool,
    pub primary_selected: bool,
    pub link_color: Option<u32>,
    pub is_link_target: bool,
    pub label: String,
    pub kind: SceneRowKind,
}

#[derive(Clone, Debug)]
pub(crate) struct NodeMeta {
    pub parent: SceneNodeId,
    pub visible: bool,
    pub locked: bool,
    pub expanded: bool,
}

impl Default for NodeMeta {
    fn default() -> Self {
        Self {
            parent: SceneNodeId::Root,
            visible: true,
            locked: false,
            expanded: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SceneState {
    pub(crate) selected: Option<SceneNodeId>,
    pub(crate) selected_nodes: Vec<SceneNodeId>,
    pub(crate) selection_anchor: Option<SceneNodeId>,
    pub(crate) root_expanded: bool,
    pub(crate) root_locked: bool,
    pub(crate) meta: HashMap<SceneNodeId, NodeMeta>,
    pub(crate) paste_parent: Option<SceneNodeId>,
    pub(crate) frozen_paint: Option<Vec<PaintItem>>,
    pub(crate) preview: bool,
    pub(crate) preview_sizes: HashMap<u64, (u32, u32)>,
    pub(crate) ordered: bool,
    /// Tree preorder is painter order: parents first, last sibling on top.
    pub(crate) children: HashMap<SceneNodeId, Vec<SceneNodeId>>,
}

impl Default for SceneState {
    fn default() -> Self {
        Self {
            selected: None,
            paste_parent: None,
            frozen_paint: None,
            preview: false,
            preview_sizes: HashMap::new(),
            ordered: false,
            selected_nodes: Vec::new(),
            selection_anchor: None,
            root_expanded: true,
            root_locked: false,
            meta: HashMap::new(),
            children: HashMap::new(),
        }
    }
}

impl SceneState {
    pub(crate) fn insert_child_back(&mut self, parent: SceneNodeId, child: SceneNodeId) {
        let list = self.children.entry(parent).or_default();
        if !list.contains(&child) {
            list.push(child);
        }
    }

    pub(crate) fn remove_from_parent(&mut self, node: &SceneNodeId) {
        if let Some(meta) = self.meta.get(node) {
            let parent = meta.parent.clone();
            if let Some(list) = self.children.get_mut(&parent) {
                list.retain(|item| item != node);
            }
        }
    }

    pub(crate) fn is_ancestor(&self, ancestor: &SceneNodeId, candidate: &SceneNodeId) -> bool {
        if ancestor == candidate {
            return true;
        }
        if *ancestor == SceneNodeId::Root {
            return true;
        }
        let mut cursor = candidate.clone();
        let mut guard = 0usize;
        while let Some(meta) = self.meta.get(&cursor) {
            if &meta.parent == ancestor {
                return true;
            }
            if meta.parent == SceneNodeId::Root || guard > 512 {
                break;
            }
            cursor = meta.parent.clone();
            guard += 1;
        }
        false
    }
}

pub fn default_tool_label(stroke: &Stroke) -> String {
    if let Some(text) = &stroke.text {
        let trimmed = text.content().trim();
        if !trimmed.is_empty() {
            let snippet: String = trimmed.chars().take(12).collect();
            return if trimmed.chars().count() > 12 {
                format!("\"{snippet}…\"")
            } else {
                format!("\"{snippet}\"")
            };
        }
    }
    match stroke.tool {
        Tool::Rectangle | Tool::RoundedRectangle => "Rect".into(),
        Tool::Ellipse => "Ellipse".into(),
        Tool::Triangle | Tool::Polygon => "Polygon".into(),
        Tool::Line => "Line".into(),
        Tool::Arrow => "Arrow".into(),
        Tool::Bezier | Tool::Polyline => "Curve".into(),
        Tool::Brush | Tool::Paintbrush => "Stroke".into(),
        Tool::Highlighter => "Highlight".into(),
        Tool::Text => "Text".into(),
        Tool::Serial => "Badge".into(),
        Tool::Mosaic => "Mosaic".into(),
        Tool::Blur => "Blur".into(),
        Tool::Magnifier => "Magnifier".into(),
        Tool::SpotRect | Tool::SpotRounded | Tool::SpotEllipse => "Spotlight".into(),
        Tool::Pan | Tool::Select | Tool::Eraser => "Node".into(),
        Tool::MagicEraser => "Magic Eraser".into(),
        Tool::Simplify => "Simplify".into(),
    }
}

impl Editor {
    pub fn active_scene_node(&self) -> SceneNodeId {
        if let Some(sel) = &self.scene.selected {
            if self.scene_node_exists(sel) {
                return sel.clone();
            }
        }
        if let Some(stack) = self.pin_layers.as_deref() {
            return SceneNodeId::Layer(stack.selected);
        }
        if self.raster.is_some() {
            return SceneNodeId::Layer(1);
        }
        SceneNodeId::Root
    }

    pub fn active_mount_parent(&self) -> SceneNodeId {
        match self.active_scene_node() {
            SceneNodeId::Root => SceneNodeId::Root,
            SceneNodeId::Layer(id) => SceneNodeId::Layer(id),
            SceneNodeId::Annotation(id) => {
                let key = SceneNodeId::Annotation(id);
                self.scene
                    .meta
                    .get(&key)
                    .map(|m| m.parent.clone())
                    .filter(|p| self.scene_node_exists(p))
                    .unwrap_or_else(|| self.default_layer_or_root())
            }
        }
    }

    pub(crate) fn default_layer_or_root(&self) -> SceneNodeId {
        if let Some(stack) = self.pin_layers.as_deref() {
            SceneNodeId::Layer(stack.selected)
        } else if self.raster.is_some() {
            SceneNodeId::Layer(1)
        } else {
            SceneNodeId::Root
        }
    }

    pub fn scene_node_exists(&self, id: &SceneNodeId) -> bool {
        match id {
            SceneNodeId::Root => true,
            SceneNodeId::Layer(layer_id) => {
                if let Some(stack) = self.pin_layers.as_deref() {
                    stack.layers.iter().any(|l| l.id == *layer_id)
                } else {
                    self.raster.is_some() && *layer_id == 1
                }
            }
            SceneNodeId::Annotation(aid) => self.elements.iter().any(|s| s.annotation_id() == aid),
        }
    }

    pub(crate) fn register_committed_annotation(&mut self, index: usize) {
        self.reconcile_scene_tree();
        let Some(stroke) = self.elements.get(index) else {
            return;
        };
        let node = SceneNodeId::Annotation(stroke.annotation_id().to_owned());
        self.scene.remove_from_parent(&node);
        let parent = self.active_mount_parent();
        self.scene.meta.insert(
            node.clone(),
            NodeMeta {
                parent: parent.clone(),
                visible: true,
                locked: false,
                expanded: true,
            },
        );
        if let Some(p_meta) = self.scene.meta.get_mut(&parent) {
            p_meta.expanded = true;
        } else if parent == SceneNodeId::Root {
            self.scene.root_expanded = true;
        }
        self.scene.insert_child_back(parent, node);
    }

    pub fn reconcile_scene_tree(&mut self) {
        let mut valid = HashSet::new();
        valid.insert(SceneNodeId::Root);

        let layer_ids: Vec<u64> = if let Some(stack) = self.pin_layers.as_deref() {
            stack.layers.iter().map(|l| l.id).collect()
        } else if self.raster.is_some() {
            vec![1]
        } else {
            Vec::new()
        };
        let default_base_locked = self.pin_layers.is_none();
        for &lid in &layer_ids {
            let key = SceneNodeId::Layer(lid);
            valid.insert(key.clone());
            if !self.scene.meta.contains_key(&key) {
                self.scene.meta.insert(
                    key.clone(),
                    NodeMeta {
                        parent: SceneNodeId::Root,
                        visible: true,
                        locked: default_base_locked && lid == 1,
                        expanded: true,
                    },
                );
                self.scene.insert_child_back(SceneNodeId::Root, key);
            }
        }

        // Legacy annotations without edges belong above the topmost raster.
        let fallback_parent = layer_ids
            .last()
            .copied()
            .map(SceneNodeId::Layer)
            .unwrap_or(SceneNodeId::Root);
        let aids: Vec<String> = self
            .elements
            .iter()
            .map(|s| s.annotation_id().to_owned())
            .collect();
        for aid in aids {
            let key = SceneNodeId::Annotation(aid);
            valid.insert(key.clone());
            if !self.scene.meta.contains_key(&key) {
                self.scene.meta.insert(
                    key.clone(),
                    NodeMeta {
                        parent: fallback_parent.clone(),
                        visible: true,
                        locked: false,
                        expanded: true,
                    },
                );
                self.scene.insert_child_back(fallback_parent.clone(), key);
            }
        }

        // Prune vanished nodes and promote any orphaned children to Root.
        let vanished: Vec<SceneNodeId> = self
            .scene
            .meta
            .keys()
            .filter(|k| !valid.contains(*k))
            .cloned()
            .collect();
        for dead in vanished {
            self.scene.remove_from_parent(&dead);
            self.scene.meta.remove(&dead);
            if let Some(orphans) = self.scene.children.remove(&dead) {
                for orphan in orphans {
                    if valid.contains(&orphan) {
                        if let Some(m) = self.scene.meta.get_mut(&orphan) {
                            m.parent = SceneNodeId::Root;
                        }
                        self.scene.insert_child_back(SceneNodeId::Root, orphan);
                    }
                }
            }
        }
        for list in self.scene.children.values_mut() {
            list.retain(|k| valid.contains(k));
        }
        for (node, meta) in &mut self.scene.meta {
            if !valid.contains(&meta.parent) || meta.parent == *node {
                meta.parent = SceneNodeId::Root;
            }
        }
        for node in valid.iter().filter(|n| **n != SceneNodeId::Root) {
            let parent = self
                .scene
                .meta
                .get(node)
                .map(|m| m.parent.clone())
                .unwrap_or(SceneNodeId::Root);
            let list = self.scene.children.entry(parent).or_default();
            if !list.contains(node) {
                list.push(node.clone());
            }
        }
        self.scene.reconcile_selection(&valid);
    }

    pub fn node_own_visible(&self, id: &SceneNodeId) -> bool {
        match id {
            SceneNodeId::Root => true,
            SceneNodeId::Layer(lid) => {
                if let Some(stack) = self.pin_layers.as_deref() {
                    stack
                        .layers
                        .iter()
                        .find(|l| l.id == *lid)
                        .is_none_or(|l| l.visible)
                } else {
                    self.scene.meta.get(id).is_none_or(|m| m.visible)
                }
            }
            SceneNodeId::Annotation(_) => self.scene.meta.get(id).is_none_or(|m| m.visible),
        }
    }

    pub fn node_own_locked(&self, id: &SceneNodeId) -> bool {
        match id {
            SceneNodeId::Root => self.scene.root_locked,
            SceneNodeId::Layer(lid) => {
                if let Some(stack) = self.pin_layers.as_deref() {
                    stack
                        .layers
                        .iter()
                        .find(|l| l.id == *lid)
                        .is_some_and(|l| l.locked)
                } else {
                    self.scene
                        .meta
                        .get(id)
                        .map_or(*lid == 1 && self.raster.is_some(), |m| m.locked)
                }
            }
            SceneNodeId::Annotation(_) => self.scene.meta.get(id).is_some_and(|m| m.locked),
        }
    }

    pub fn node_effective_visible(&self, id: &SceneNodeId) -> bool {
        let mut cur = id.clone();
        let mut guard = 0usize;
        loop {
            if !self.node_own_visible(&cur) {
                return false;
            }
            if cur == SceneNodeId::Root || guard > 512 {
                return true;
            }
            let Some(meta) = self.scene.meta.get(&cur) else {
                return true;
            };
            cur = meta.parent.clone();
            guard += 1;
        }
    }

    pub fn node_effective_locked(&self, id: &SceneNodeId) -> bool {
        self.scene.root_locked || self.node_own_locked(id)
    }

    pub fn element_effective_visible(&self, index: usize) -> bool {
        let Some(stroke) = self.elements.get(index) else {
            return false;
        };
        let key = SceneNodeId::Annotation(stroke.annotation_id().to_owned());
        self.node_effective_visible(&key)
    }

    pub fn element_effective_locked(&self, index: usize) -> bool {
        let Some(stroke) = self.elements.get(index) else {
            return false;
        };
        let key = SceneNodeId::Annotation(stroke.annotation_id().to_owned());
        self.node_effective_locked(&key)
    }
}
