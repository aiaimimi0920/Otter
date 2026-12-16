//! In-process subtree snapshot. Pixel owners are shared; identities and parent edges
//! are remapped only on insertion, never serialized onto the public clipboard.
use super::*;
use crate::{
    editor::{annotation_id::AnnotationId, MAX_ELEMENTS, MAX_TOTAL_POINTS},
    layer_raster::{blank, LayerError, Plane},
    pin_layers::{Layer, LayerStack, MAX_LAYERS},
    viewport::Point,
};
type Node = SceneNodeId;

#[derive(Clone, Debug)]
pub struct LayerClipboardPayload {
    pub size: (u32, u32),
    layers: Vec<Layer>,
    strokes: Vec<Stroke>,
    // Painter preorder includes folded descendants.
    tree: Vec<(Node, NodeMeta)>,
}

impl Editor {
    pub fn scene_stack(&self, base: &str) -> Result<LayerStack, LayerError> {
        if self.draft.is_some() || self.crop_view().is_some() {
            return Err(LayerError::Invalid);
        }
        let r = self.layers().ok_or(LayerError::Invalid)?;
        if r.annotations.is_some() {
            return Err(LayerError::Invalid);
        }
        if let Some(stack) = self.pin_layers() {
            return Ok(stack.clone());
        }
        let mut stack = LayerStack::from_base(r.size, r.base.clone(), base.into())?;
        stack.layers[0].locked = self.node_own_locked(&Node::Layer(1));
        Ok(stack)
    }

    pub(super) fn scene_subset(&mut self, nodes: &[Node]) -> Result<Vec<Node>, LayerError> {
        self.reconcile_scene_tree();
        if nodes.is_empty()
            || nodes
                .iter()
                .any(|n| *n != Node::Root && !self.scene.meta.contains_key(n))
        {
            return Err(LayerError::Stale);
        }
        let selected: HashSet<_> = nodes.iter().collect();
        let mut pending = vec![(&Node::Root, false)];
        let mut order = Vec::new();
        while let Some((id, inherited)) = pending.pop() {
            let include = inherited || selected.contains(id);
            if include && *id != Node::Root {
                order.push(id.clone());
            }
            if let Some(children) = self.scene.children.get(id) {
                pending.extend(children.iter().rev().map(|n| (n, include)));
            }
        }
        Ok(order)
    }

    pub fn can_extract_scene(&mut self, nodes: &[Node]) -> bool {
        self.scene_subset(nodes).is_ok_and(|set| {
            !set.is_empty()
                && set.len() < self.scene.meta.len()
                && !set.iter().any(|n| self.node_effective_locked(n))
        })
    }

    pub fn capture_scene_payload(
        &mut self,
        nodes: &[Node],
        base: &str,
    ) -> Result<LayerClipboardPayload, LayerError> {
        let stack = self.scene_stack(base)?;
        let order = self.scene_subset(nodes)?;
        if order.is_empty() {
            return Err(LayerError::Empty);
        }
        let included: HashSet<_> = order.iter().collect();
        let layers = stack
            .layers
            .into_iter()
            .filter(|l| included.contains(&Node::Layer(l.id)))
            .collect();
        let strokes = self
            .elements
            .iter()
            .filter(|s| included.contains(&annotation(s)))
            .cloned()
            .collect();
        let tree = order
            .iter()
            .map(|id| {
                let mut meta = self.scene.meta[id].clone();
                if !included.contains(&meta.parent) {
                    meta.parent = Node::Root;
                }
                (id.clone(), meta)
            })
            .collect();
        Ok(LayerClipboardPayload {
            size: stack.size,
            layers,
            strokes,
            tree,
        })
    }

    pub fn remove_scene_payload(
        &mut self,
        payload: &LayerClipboardPayload,
        base: &str,
    ) -> Result<LayerStack, LayerError> {
        let mut stack = self.scene_stack(base)?;
        let ids: HashSet<_> = payload.tree.iter().map(|(n, _)| n).collect();
        if ids.iter().any(|n| self.node_effective_locked(n)) {
            return Err(LayerError::Locked);
        }
        stack.layers.retain(|l| !ids.contains(&Node::Layer(l.id)));
        if stack.layers.is_empty() {
            if self.elements.iter().all(|s| ids.contains(&annotation(s))) {
                return Err(LayerError::Boundary);
            }
            stack.layers.push(transparent(stack.size, base)?);
        }
        if stack.index(stack.selected).is_err() {
            stack.selected = stack.layers.last().unwrap().id;
        }
        self.elements.retain(|s| !ids.contains(&annotation(s)));
        self.scene.focus_only(Node::Layer(stack.selected));
        Ok(stack)
    }
}

fn annotation(s: &Stroke) -> Node {
    Node::Annotation(s.annotation_id().to_owned())
}
fn transparent(size: (u32, u32), base: &str) -> Result<Layer, LayerError> {
    let mut layer = Layer::new(
        1,
        base.into(),
        Plane {
            size,
            offset: (0, 0),
            pixels: blank(size)?,
        },
    );
    layer.locked = true;
    Ok(layer)
}

impl LayerClipboardPayload {
    pub(super) fn from_parts(
        size: (u32, u32),
        layers: Vec<Layer>,
        strokes: Vec<Stroke>,
        tree: Vec<(Node, NodeMeta)>,
    ) -> Self {
        Self {
            size,
            layers,
            strokes,
            tree,
        }
    }

    pub fn from_images(size: (u32, u32), layers: Vec<Layer>) -> Self {
        let tree = layers
            .iter()
            .map(|l| (Node::Layer(l.id), NodeMeta::default()))
            .collect();
        Self {
            size,
            layers,
            tree,
            strokes: Vec::new(),
        }
    }

    /// The anchor is in source pixel coordinates, not the center of the host window.
    pub fn center(&self) -> (i32, i32) {
        let (x, y, right, bottom) = self.bounds();
        (x.midpoint(right), y.midpoint(bottom))
    }

    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        let mut bounds = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        let mut include = |x: i32, y: i32| {
            bounds.0 = bounds.0.min(x);
            bounds.1 = bounds.1.min(y);
            bounds.2 = bounds.2.max(x);
            bounds.3 = bounds.3.max(y);
        };
        for l in &self.layers {
            include(l.offset.0, l.offset.1);
            include(
                l.offset.0.saturating_add(l.size.0 as i32),
                l.offset.1.saturating_add(l.size.1 as i32),
            );
        }
        for s in &self.strokes {
            for p in &s.points {
                include(p.x as i32, p.y as i32);
            }
        }
        bounds
    }

    pub fn standalone(&self, base: &str) -> Result<(Editor, LayerStack), LayerError> {
        let mut editor = Editor::default();
        let mut stack = LayerStack {
            size: self.size,
            layers: Vec::new(),
            selected: 1,
        };
        if self.layers.is_empty() {
            stack.layers.push(transparent(self.size, base)?);
            editor.pin_layers = Some(Box::new(stack.clone()));
        }
        self.append(&mut editor, &mut stack, (0, 0))?;
        Ok((editor, stack))
    }

    /// Replace the link at its exact sibling slot. Preserve local children above the restored forest.
    pub fn expand_link(
        &self,
        editor: &mut Editor,
        stack: &mut LayerStack,
        id: u64,
    ) -> Result<(), LayerError> {
        editor.pin_layers = Some(Box::new(stack.clone()));
        editor.reconcile_scene_tree();
        let key = Node::Layer(id);
        let index = stack.index(id)?;
        let old = stack.layers[index].clone();
        let parent = editor
            .scene
            .meta
            .get(&key)
            .ok_or(LayerError::Stale)?
            .parent
            .clone();
        let slot = editor.scene.children[&parent]
            .iter()
            .position(|k| k == &key)
            .ok_or(LayerError::Stale)?;
        if self.layers.len() == 1 && self.strokes.is_empty() {
            stack.layers[index].locked = false;
            stack.layers[index].name = self.layers[0].name.clone();
            return Ok(());
        }
        let mut forest = self.clone();
        for layer in &mut forest.layers {
            layer.locked = false;
            layer.visible &= old.visible;
            layer.opacity = crate::layer_raster::mul(layer.opacity, old.opacity);
        }
        for (_, meta) in &mut forest.tree {
            meta.locked = false;
            meta.visible &= old.visible;
            meta.expanded = true;
        }
        for stroke in &mut forest.strokes {
            stroke.opacity *= old.opacity as f32 / 255.;
        }
        stack.layers.remove(index);
        // Keep the old id reserved until remapping has finished, even at MAX_LAYERS.
        let max_id = stack.layers.iter().map(|l| l.id).max().unwrap_or(0).max(id);
        forest.insert(editor, stack, old.offset, parent.clone(), max_id)?;
        let scene = &mut editor.scene;
        let mut roots = scene.selected_nodes.clone();
        let siblings = scene.children.get_mut(&parent).ok_or(LayerError::Stale)?;
        siblings.retain(|n| n != &key && !roots.contains(n));
        if let Some(children) = scene.children.remove(&key) {
            for n in &children {
                scene.meta.get_mut(n).ok_or(LayerError::Stale)?.parent = parent.clone();
            }
            roots.extend(children);
        }
        scene.meta.remove(&key);
        scene
            .children
            .get_mut(&parent)
            .unwrap()
            .splice(slot..slot, roots);
        editor.pin_layers = Some(Box::new(stack.clone()));
        Ok(())
    }

    /// Operate on a private candidate only. No IDs are reused within the target.
    pub fn append(
        &self,
        editor: &mut Editor,
        stack: &mut LayerStack,
        delta: (i32, i32),
    ) -> Result<(), LayerError> {
        self.append_into(editor, stack, delta, Node::Root)
    }

    pub fn append_into(
        &self,
        editor: &mut Editor,
        stack: &mut LayerStack,
        delta: (i32, i32),
        parent: Node,
    ) -> Result<(), LayerError> {
        let max_id = stack.layers.iter().map(|l| l.id).max().unwrap_or(0);
        self.insert(editor, stack, delta, parent, max_id)
    }

    fn insert(
        &self,
        editor: &mut Editor,
        stack: &mut LayerStack,
        delta: (i32, i32),
        parent: Node,
        mut id: u64,
    ) -> Result<(), LayerError> {
        if !editor.scene_node_exists(&parent) {
            return Err(LayerError::Stale);
        }
        if self.tree.is_empty() || editor.scene.root_locked {
            return Err(LayerError::Locked);
        }
        if stack.layers.len() + self.layers.len() > MAX_LAYERS
            || editor.elements.len() + self.strokes.len() > MAX_ELEMENTS
            || editor.retained_points + self.strokes.iter().map(|s| s.points.len()).sum::<usize>()
                > MAX_TOTAL_POINTS
        {
            return Err(LayerError::Budget);
        }
        editor.reconcile_scene_tree();
        let mut mapping = HashMap::from([(Node::Root, parent.clone())]);
        for src in &self.layers {
            id = id.checked_add(1).ok_or(LayerError::Invalid)?;
            let mut l = src.clone();
            l.id = id;
            l.locked = false;
            l.offset = (
                l.offset.0.saturating_add(delta.0).clamp(-65536, 65536),
                l.offset.1.saturating_add(delta.1).clamp(-65536, 65536),
            );
            mapping.insert(Node::Layer(src.id), Node::Layer(id));
            stack.layers.push(l);
            stack.selected = id;
        }
        let offset = Point {
            x: delta.0 as f32,
            y: delta.1 as f32,
        };
        for src in &self.strokes {
            let mut stroke = src.clone();
            stroke
                .update_translation_preview(src, offset)
                .map_err(|_| LayerError::Invalid)?;
            stroke.annotation_id = AnnotationId::new().map_err(|_| LayerError::Invalid)?;
            mapping.insert(annotation(src), annotation(&stroke));
            if stroke.tool == Tool::Serial && stroke.review_mark().is_none() {
                editor.serial_count = editor
                    .serial_count
                    .checked_add(1)
                    .ok_or(LayerError::Budget)?;
            }
            editor.elements.push(stroke);
        }
        let scene = &mut editor.scene;
        scene.root_expanded = true;
        scene.selected_nodes.clear();
        scene.paste_parent = None;
        if let Some(m) = scene.meta.get_mut(&parent) {
            m.expanded = true;
        }
        for (old, meta) in &self.tree {
            let node = mapping[old].clone();
            let mut meta = meta.clone();
            meta.locked = false;
            meta.parent = mapping[&meta.parent].clone();
            if meta.parent == parent {
                scene.selected_nodes.push(node.clone());
            }
            scene.insert_child_back(meta.parent.clone(), node.clone());
            scene.meta.insert(node, meta);
        }
        scene.selected = scene.selected_nodes.last().cloned();
        scene.selection_anchor = scene.selected.clone();
        stack.validate()
    }
}
