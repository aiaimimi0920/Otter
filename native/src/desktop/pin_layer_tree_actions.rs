//! SceneTree action dispatch: bridges immediate Editor subtree/selection actions and worker-composed raster layer actions.
use super::{pin_layer_tree_paint::layout::Action, State};
use crate::{
    editor::{
        scene_tree::{DropZone, FlatSceneRow, SceneNodeId, SceneRowKind},
        Tool,
    },
    ui_text::text as tr,
};
use otter_runtime::pin_layers::Edit as LayerEdit;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Clone, Debug)]
pub(in crate::desktop) enum DeferredLayerCommand {
    LayerEdit {
        layer_id: u64,
        edit: LayerEdit,
    },
    MoveScene(SceneNodeId, SceneNodeId, DropZone),
    LayerBatchEdit {
        layer_ids: Vec<u64>,
        edit: LayerEdit,
    },
    ExtractNodes {
        nodes: Vec<SceneNodeId>,
        remove_source: bool,
    },
    MergeSelected(Vec<SceneNodeId>),
    MergeAll,
    DeleteNodes(Vec<SceneNodeId>),
    CopyClipboard(Vec<SceneNodeId>),
    Paste(std::sync::Arc<crate::editor::scene_tree::LayerClipboardPayload>),
    DropNodes(Vec<SceneNodeId>, POINT),
    DropPin(crate::workspace_id::UnitId, Option<POINT>),
    Link(POINT),
    Unlink(Option<Vec<u64>>),
    Import(Vec<std::path::PathBuf>, Option<POINT>),
    ImportReady(
        std::rc::Rc<crate::editor::scene_tree::LayerClipboardPayload>,
        Option<POINT>,
    ),
}

pub(super) fn capture_tree(state: &State) -> Vec<FlatSceneRow> {
    let Ok(mut c) = state.canvas.try_borrow_mut() else {
        return Vec::new();
    };
    let mut rows = c
        .editor
        .flatten_scene_rows(tr("pin-layer-tree-root"), tr("pin-layer-base"));
    for row in &mut rows {
        match row.id {
            SceneNodeId::Root => row.link_color = state.source_link_color.get(),
            SceneNodeId::Layer(id) => {
                row.link_color = state.linked_target_layers.borrow().get(&id).copied();
                row.is_link_target = row.link_color.is_some();
            }
            _ => {}
        }
        if let SceneRowKind::Annotation(tool) = row.kind {
            if !row.label.starts_with('"') {
                if let Some(name) = localized_tool_name(tool) {
                    row.label = name.to_owned();
                }
            }
        }
    }
    rows
}

pub(in crate::desktop) fn sync_canvas_subtree_selection(state: &State) {
    let tab_is_layers = state
        .pin_settings
        .try_borrow()
        .is_ok_and(|s| s.is_layers_open());
    let Ok(mut c) = state.canvas.try_borrow_mut() else {
        return;
    };
    if c.crop_mode || c.ruler.enabled || c.tool != Tool::Select || !c.selection_enabled {
        c.layer_tree_edit = false;
        return;
    }
    c.cancel_gesture();
    c.layer_tree_edit = tab_is_layers && !c.editor.selected_unlocked_layer_ids().is_empty();
    let indices = c.editor.selected_subtree_element_indices();
    let rev = c.editor.revision();
    c.selected = indices.first().map(|&i| (i, rev));
    c.multi_selection = (indices.len() > 1).then_some((indices, rev));
}

unsafe fn notify_changed(owner: HWND, state: &State) {
    state.hit_region.borrow_mut().invalidate();
    let _ = InvalidateRect(Some(owner), None, false);
    super::tool_panel::refresh(owner);
}

pub(in crate::desktop) unsafe fn enqueue_layer_edit(
    owner: HWND,
    state: &State,
    layer_id: u64,
    edit: LayerEdit,
) {
    if matches!(
        edit,
        LayerEdit::Move(..) | LayerEdit::Opacity(_) | LayerEdit::Scale(_) | LayerEdit::Rotate90
    ) {
        let layer_ids = state
            .canvas
            .borrow_mut()
            .editor
            .selected_unlocked_layer_ids();
        if layer_ids.contains(&layer_id) {
            enqueue(
                owner,
                state,
                DeferredLayerCommand::LayerBatchEdit { layer_ids, edit },
            );
        }
        return;
    }
    enqueue(
        owner,
        state,
        DeferredLayerCommand::LayerEdit { layer_id, edit },
    );
}

pub(in crate::desktop) unsafe fn enqueue(owner: HWND, state: &State, cmd: DeferredLayerCommand) {
    if let Ok(mut s) = state.pin_settings.try_borrow_mut() {
        s.pending_layer_cmd = Some(cmd);
    }
    let _ = PostMessageW(
        Some(owner),
        windows::Win32::UI::WindowsAndMessaging::WM_NULL,
        WPARAM(0),
        LPARAM(0),
    );
}

pub(in crate::desktop) fn enter_edit(state: &State) {
    if let Ok(mut c) = state.canvas.try_borrow_mut() {
        if c.crop_mode || c.ruler.enabled || c.live_pin || state.live_pin.get() {
            return;
        }
        c.selection_enabled = true;
        if c.tool != Tool::Select {
            c.select_tool(Tool::Select);
        }
    }
    sync_canvas_subtree_selection(state);
}

pub(in crate::desktop) unsafe fn select_node_modified(
    owner: HWND,
    state: &State,
    id: SceneNodeId,
    ctrl: bool,
    shift: bool,
) {
    let is_root = matches!(id, SceneNodeId::Root);
    if let Ok(mut c) = state.canvas.try_borrow_mut() {
        let order = if shift {
            c.editor
                .flatten_scene_rows("", "")
                .into_iter()
                .map(|r| r.id)
                .collect()
        } else {
            Vec::new()
        };
        c.editor.select_scene_node_modified(id, ctrl, shift, &order);
    }
    enter_edit(state);
    notify_changed(owner, state);
    super::pin_ai_spatial::clear_recent_element(state);
    super::pin_ai_spatial::observe_canvas_selection(owner, state, is_root);
}

pub(super) unsafe fn toggle_expand(owner: HWND, state: &State, id: &SceneNodeId) {
    let changed = state
        .canvas
        .try_borrow_mut()
        .is_ok_and(|mut c| c.editor.toggle_scene_expanded(id));
    if changed {
        super::tool_panel::refresh(owner);
    }
}

pub(super) unsafe fn toggle_visible(owner: HWND, state: &State, id: &SceneNodeId) {
    if let SceneNodeId::Layer(lid) = id {
        enqueue(
            owner,
            state,
            DeferredLayerCommand::LayerEdit {
                layer_id: *lid,
                edit: LayerEdit::ToggleVisible,
            },
        );
        return;
    }
    let changed = state
        .canvas
        .try_borrow_mut()
        .ok()
        .and_then(|mut c| c.editor.toggle_scene_node_visible(id).ok())
        .unwrap_or(false);
    if changed {
        sync_canvas_subtree_selection(state);
        notify_changed(owner, state);
    }
}

pub(in crate::desktop) unsafe fn toggle_lock(owner: HWND, state: &State, id: &SceneNodeId) {
    let changed = state
        .canvas
        .try_borrow_mut()
        .ok()
        .and_then(|mut c| c.editor.toggle_scene_node_locked(id).ok())
        .unwrap_or(false);
    if changed {
        sync_canvas_subtree_selection(state);
        notify_changed(owner, state);
    }
}

pub(super) unsafe fn drop_node(
    owner: HWND,
    state: &State,
    source: &SceneNodeId,
    target: &SceneNodeId,
    zone: DropZone,
) {
    let Ok(mut c) = state.canvas.try_borrow_mut() else {
        return;
    };
    if c.editor.pin_layers().is_some() {
        drop(c);
        // Commit hierarchy and composed pixels together, never as two undo steps.
        enqueue(
            owner,
            state,
            DeferredLayerCommand::MoveScene(source.clone(), target.clone(), zone),
        );
    } else if c
        .editor
        .move_scene_node(source, target, zone)
        .unwrap_or(false)
    {
        drop(c);
        sync_canvas_subtree_selection(state);
        notify_changed(owner, state);
    }
}

pub(in crate::desktop) unsafe fn extract_selected_to_new_pin(
    owner: HWND,
    state: &State,
    remove_source: bool,
) {
    let nodes = state.canvas.borrow().editor.selected_scene_nodes();
    enqueue(
        owner,
        state,
        DeferredLayerCommand::ExtractNodes {
            nodes,
            remove_source,
        },
    );
}

pub(in crate::desktop) unsafe fn enqueue_merge_selected(owner: HWND, state: &State) {
    let nodes = state.canvas.borrow().editor.selected_scene_nodes();
    enqueue(owner, state, DeferredLayerCommand::MergeSelected(nodes));
}

pub(in crate::desktop) unsafe fn enqueue_merge_all(owner: HWND, state: &State) {
    enqueue(owner, state, DeferredLayerCommand::MergeAll);
}

pub(in crate::desktop) unsafe fn enqueue_delete_selected(owner: HWND, state: &State) {
    let nodes = state.canvas.borrow().editor.selected_scene_nodes();
    enqueue(owner, state, DeferredLayerCommand::DeleteNodes(nodes));
}

pub(in crate::desktop) unsafe fn enqueue_shift_drag_layers_to_point(
    owner: HWND,
    state: &State,
    nodes: Vec<SceneNodeId>,
    screen_pt: POINT,
) {
    enqueue(
        owner,
        state,
        DeferredLayerCommand::DropNodes(nodes, screen_pt),
    );
}

fn linked_selection(state: &State) -> Vec<u64> {
    let links = state.linked_target_layers.borrow();
    state
        .canvas
        .borrow()
        .editor
        .selected_scene_nodes()
        .into_iter()
        .filter_map(|n| match n {
            SceneNodeId::Layer(id) if links.contains_key(&id) => Some(id),
            _ => None,
        })
        .collect()
}
pub(in crate::desktop) fn has_any_source_links(state: &State) -> bool {
    state.source_link_color.get().is_some() || !linked_selection(state).is_empty()
}
pub(in crate::desktop) unsafe fn enqueue_unlink_source_or_selected(owner: HWND, state: &State) {
    let ids = linked_selection(state);
    enqueue(
        owner,
        state,
        DeferredLayerCommand::Unlink((!ids.is_empty()).then_some(ids)),
    );
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::desktop) struct ContextMenuAvailability {
    pub can_detach_to_pin: bool,
    pub can_copy_to_pin: bool,
    pub can_merge_layers: bool,
    pub can_merge_all: bool,
    pub can_delete_layers: bool,
    pub can_unlink: bool,
}
pub(in crate::desktop) fn menu_availability(state: &State) -> ContextMenuAvailability {
    capabilities(state).0
}

fn capabilities(state: &State) -> (ContextMenuAvailability, Option<u64>) {
    if !super::pin_egress_shortcuts::eligible(state) {
        return Default::default();
    }
    let can_unlink = has_any_source_links(state);
    let mut c = state.canvas.borrow_mut();
    let nodes = c.editor.selected_scene_nodes();
    let stack = c.editor.scene_stack(tr("pin-layer-base")).ok();
    let clean_scene = stack.is_some() && super::translation_layer::visible(&c, None).is_none();
    // A locked original is the default and is a valid insertion point for an
    // independent transparent layer. A locked document isn't editable.
    let insert_above = stack
        .filter(|s| {
            clean_scene
                && s.layers.len() < otter_runtime::pin_layers::MAX_LAYERS
                && !c.editor.node_own_locked(&SceneNodeId::Root)
        })
        .map(|s| s.selected);
    let can_extract = clean_scene && c.editor.can_extract_scene(&nodes);
    (
        ContextMenuAvailability {
            can_copy_to_pin: clean_scene && !nodes.is_empty(),
            can_detach_to_pin: can_extract,
            can_merge_layers: clean_scene && c.editor.can_merge_scene(&nodes, tr("pin-layer-base")),
            can_merge_all: clean_scene && c.editor.can_merge_all_scene(tr("pin-layer-base")),
            can_delete_layers: can_extract,
            can_unlink,
        },
        insert_above,
    )
}

pub(super) fn footer_enabled(state: &State) -> [bool; 3] {
    let (menu, insertion) = capabilities(state);
    [
        insertion.is_some(),
        menu.can_merge_layers,
        menu.can_delete_layers,
    ]
}

fn accepts_command(state: &State) -> bool {
    state
        .pin_settings
        .try_borrow()
        .is_ok_and(|s| s.is_layers_open() && s.pending_layer_cmd.is_none())
}

pub(super) unsafe fn activate(owner: HWND, state: &State, action: Action) {
    if !accepts_command(state) {
        return;
    }
    // Never trust the last painted availability after a drag, lock or undo.
    let (menu, insertion) = capabilities(state);
    match action {
        Action::New => {
            if let Some(id) = insertion {
                enqueue_layer_edit(owner, state, id, LayerEdit::Blank);
            }
        }
        Action::Merge if menu.can_merge_layers => enqueue_merge_selected(owner, state),
        Action::Delete if menu.can_delete_layers => enqueue_delete_selected(owner, state),
        _ => {}
    }
}

pub(super) fn can_rename(state: &State, id: u64) -> bool {
    if !accepts_command(state) || !super::pin_egress_shortcuts::eligible(state) {
        return false;
    }
    let c = state.canvas.borrow();
    let node = SceneNodeId::Layer(id);
    c.editor.active_scene_node() == node
        && !c.editor.node_effective_locked(&node)
        && c.editor.scene_stack(tr("pin-layer-base")).is_ok()
        && super::translation_layer::visible(&c, None).is_none()
}

fn localized_tool_name(tool: Tool) -> Option<&'static str> {
    let mapped = match tool {
        Tool::RoundedRectangle => Tool::Rectangle,
        Tool::Arrow => Tool::Line,
        Tool::Polyline => Tool::Bezier,
        Tool::Highlighter => Tool::Paintbrush,
        Tool::SpotRounded | Tool::SpotEllipse => Tool::SpotRect,
        other => other,
    };
    super::tool_commands::TOOLS
        .iter()
        .find(|entry| entry.tool == mapped)
        .map(|entry| entry.label().split('\t').next().unwrap_or(entry.label()))
}
