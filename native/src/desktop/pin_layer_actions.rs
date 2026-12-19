//! Application-level entry. No Canvas borrow survives a dialog, a worker, or HWND creation.
use super::{Application, DocumentWindow, State};
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "pin_layer_actions_tests.rs"]
mod tests;
use crate::{
    desktop::{
        file_dialog,
        image::Image,
        modal_message, pin_egress_shortcuts as egress,
        pin_layer_panel::{Action, Panel},
        pin_palette_source::Source,
    },
    editor::{DocumentStamp, Editor, PreparedPinLayers as Prepared},
    loom_image_task::{Candidate, Kind},
    pixels::Pixels,
    ui_text::text as tr,
};
use otter_core::layer_raster::Plane;
use otter_runtime::pin_layers::{Edit, Layer, LayerError, LayerStack};
use windows::{
    core::{Error, Result},
    Win32::{Foundation::*, Graphics::Gdi::InvalidateRect, UI::WindowsAndMessaging::*},
};

#[path = "pin_layer_history.rs"]
mod history;
#[path = "pin_layer_merge.rs"]
mod merge;
#[path = "pin_layer_transfer.rs"]
mod transfer;
#[path = "pin_layer_worker.rs"]
mod worker;
pub(super) use history::Detached;
#[path = "pin_source_links.rs"]
mod links;
#[path = "pin_layer_payload.rs"]
pub(in crate::desktop) mod payload;
#[path = "pin_layer_preview.rs"]
pub(in crate::desktop) mod preview;
pub(super) use links::Registry;
pub(in crate::desktop) use links::{link_pin_into_target_pin, unlink_for_pin_or_layers};
pub(in crate::desktop) use payload::{
    capture_layer_payload, copy_pin_into_target_pin, copy_selected_nodes_to_drop_point,
    paste_layer_payload_into_pin, resolve_pin_drop_target,
};

pub(in crate::desktop) const LAYERS: usize = 0x24b0;
pub(in crate::desktop) const AI: usize = 0x24b1;
pub(super) fn handles(id: usize) -> bool {
    matches!(id, LAYERS | AI)
}
fn stale() -> Error {
    Error::new(E_ABORT, tr("pin-layer-conflict"))
}
fn failure(e: LayerError) -> Error {
    if matches!(e, LayerError::Cancelled | LayerError::Stale) {
        return stale();
    }
    let key = match e {
        LayerError::Budget => "pin-ai-limit",
        LayerError::Locked => "pin-layers-read-only",
        LayerError::Boundary => "pin-layer-boundary",
        LayerError::Clipped => "pin-layer-clipped",
        LayerError::Empty => "pin-layer-empty",
        _ => "pin-layers-unavailable",
    };
    Error::new(E_FAIL, tr(key))
}

unsafe fn document(app: &Application, hwnd: HWND) -> Result<&DocumentWindow> {
    let doc = app
        .documents
        .iter()
        .find(|d| d.window.0 == hwnd && d.is_alive())
        .ok_or_else(stale)?;
    let s = &doc.state;
    if !app.workspace.contains(&s.unit_id)
        || app.link_owner_blocked(&s.unit_id)
        || s.session_end.paused()
        || !egress::eligible(s)
        || s.canvas.borrow().editor.draft().is_some()
        || !IsWindowVisible(hwnd).as_bool()
        || IsIconic(hwnd).as_bool()
    {
        return Err(stale());
    }
    Ok(doc)
}

struct Frozen {
    stamp: DocumentStamp,
    stack: LayerStack,
    preview: Pixels,
}
impl Frozen {
    fn clone_or_base_stack(
        c: &crate::desktop::Canvas,
        r: &crate::erase_layers::Layers,
    ) -> Result<LayerStack> {
        match c.editor.pin_layers() {
            Some(stack) => Ok(stack.clone()),
            None => {
                let mut s =
                    LayerStack::from_base(r.size, r.base.clone(), tr("pin-layer-base").to_owned())
                        .map_err(failure)?;
                s.layers[0].locked = c
                    .editor
                    .node_own_locked(&crate::editor::scene_tree::SceneNodeId::Layer(1));
                Ok(s)
            }
        }
    }

    unsafe fn capture(d: &DocumentWindow) -> Result<Self> {
        let state = &d.state;
        let c = state.canvas.borrow();
        let stamp = c.editor.document_stamp();
        let r = c.editor.layers().ok_or_else(stale)?;
        // A redaction, translation or crop is a hard boundary. Never reopen the covered source
        // through a layer thumbnail. A replacement keeps the old editable version in undo only.
        if c.editor.elements().is_empty()
            && c.editor.crop_view().is_none()
            && r.annotations.is_none()
            && crate::desktop::translation_layer::visible(&c, None).is_none()
        {
            return Ok(Self {
                stamp,
                stack: Self::clone_or_base_stack(&c, r)?,
                preview: r.base.clone(),
            });
        }
        let layered = c.editor.pin_layers().is_some();
        drop(c);
        if layered {
            return Err(Error::new(E_FAIL, tr("pin-layer-overlay")));
        }
        let (source, evidence) = Source::capture_document(state).ok_or_else(stale)?;
        let image = worker::run(d, move |stop| source.compose(stop))?;
        if !evidence.current(state) {
            return Err(stale());
        }
        let mut stack = LayerStack::from_base(
            (image.width, image.height),
            image.pixels.clone(),
            tr("pin-layer-base").to_owned(),
        )
        .map_err(failure)?;
        stack.layers[0].locked = true;
        Ok(Self {
            stamp,
            stack,
            preview: image.pixels,
        })
    }

    unsafe fn capture_layers_preserving_vectors(d: &DocumentWindow) -> Result<Self> {
        let state = &d.state;
        let c = state.canvas.borrow();
        let stamp = c.editor.document_stamp();
        let r = c.editor.layers().ok_or_else(stale)?;
        Ok(Self {
            stamp,
            stack: Self::clone_or_base_stack(&c, r)?,
            preview: r.base.clone(),
        })
    }
}

unsafe fn refresh(doc: &DocumentWindow) {
    let s = &doc.state;
    let hwnd = doc.window.0;
    {
        let mut c = s.canvas.borrow_mut();
        c.selected = None;
        c.multi_selection = None;
        c.sync_raster_source();
    }
    s.hit_region.borrow_mut().invalidate();
    // Unlike ordinary menu commands, panel actions bypass menu_transition::finish.
    // Keep placement and the applied base in step even for a free edit with a new grid.
    if let Err(error) = crate::desktop::menu_transition::finish(hwnd, s) {
        eprintln!("native-layer-presentation: {error}");
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
    crate::desktop::pin_layer_tree_actions::sync_canvas_subtree_selection(s);
    crate::desktop::tool_panel::refresh(hwnd);
}

unsafe fn apply(app: &Application, hwnd: HWND, plan: Prepared) -> Result<()> {
    let d = document(app, hwnd)?;
    if !d.state.canvas.borrow_mut().editor.commit_pin_layers(plan) {
        return Err(stale());
    }
    refresh(d);
    Ok(())
}

unsafe fn apply_preserving_annotations(
    app: &Application,
    hwnd: HWND,
    plan: Prepared,
) -> Result<()> {
    let d = document(app, hwnd)?;
    let plan = {
        let c = d.state.canvas.borrow();
        plan.preserving_annotations_from(&c.editor)
    };
    if !d.state.canvas.borrow_mut().editor.commit_pin_layers(plan) {
        return Err(stale());
    }
    let stamp = d.state.canvas.borrow().editor.document_stamp();
    crate::desktop::pin_settings::adopt_layer_document(&d.state, stamp);
    refresh(d);
    Ok(())
}

#[inline(never)]
unsafe fn run_batch_layer_edit(
    app: &Application,
    hwnd: HWND,
    layer_ids: Vec<u64>,
    edit: Edit,
) -> Result<()> {
    let d = document(app, hwnd)?;
    let (stamp, candidate) = payload::snapshot(&d.state)?;
    let plan = worker::run(d, move |stop| {
        Prepared::batch(
            stamp,
            candidate,
            &layer_ids,
            edit,
            tr("pin-layer-base"),
            crate::blur::cancel_check(stop),
        )
        .map_err(failure)
    })?;
    payload::commit(app, hwnd, plan)
}

#[inline(never)]
unsafe fn run_single_layer_edit(
    app: &Application,
    hwnd: HWND,
    layer_id: u64,
    edit: Edit,
) -> Result<()> {
    let d = document(app, hwnd)?;
    let frozen = Frozen::capture_layers_preserving_vectors(d)?;
    let plan = worker::run(d, move |stop| {
        let mut stack = frozen.stack;
        stack.selected = layer_id;
        let next = stack.edited(edit).map_err(failure)?;
        worker::compose(frozen.stamp, next, stop)
    })?;
    apply_preserving_annotations(app, hwnd, plan)
}

#[inline(never)]
unsafe fn run_move_scene_node(
    app: &Application,
    hwnd: HWND,
    source: crate::editor::scene_tree::SceneNodeId,
    target: crate::editor::scene_tree::SceneNodeId,
    zone: crate::editor::scene_tree::DropZone,
) -> Result<()> {
    let d = document(app, hwnd)?;
    let (stamp, mut candidate) = payload::snapshot(&d.state)?;
    let plan = worker::run(d, move |stop| {
        if !candidate
            .move_scene_node(&source, &target, zone)
            .map_err(|_| stale())?
        {
            return Ok(None);
        }
        let stack = candidate
            .scene_stack(tr("pin-layer-base"))
            .map_err(failure)?;
        Prepared::scene(stamp, candidate, stack, crate::blur::cancel_check(stop))
            .map(Some)
            .map_err(failure)
    })?;
    plan.map_or(Ok(()), |p| payload::commit(app, hwnd, p))
}

#[inline(never)]
pub(in crate::desktop) unsafe fn execute_tree_command(
    app: &mut Application,
    hwnd: HWND,
    cmd: crate::desktop::pin_layer_tree_actions::DeferredLayerCommand,
) -> Result<()> {
    use crate::desktop::pin_layer_tree_actions::DeferredLayerCommand as Cmd;
    let d = document(app, hwnd)?;
    match cmd {
        Cmd::LayerBatchEdit { layer_ids, edit } => run_batch_layer_edit(app, hwnd, layer_ids, edit),
        Cmd::CopyClipboard(nodes) => payload::copy_clipboard(app, hwnd, &nodes),
        Cmd::Paste(p) => {
            let parent = d.state.canvas.borrow().editor.paste_parent();
            payload::paste_at(app, hwnd, &p, None, parent)
        }
        Cmd::DropNodes(nodes, pt) => copy_selected_nodes_to_drop_point(app, hwnd, &nodes, pt),
        Cmd::DropPin(unit, pt) => {
            let source = app.source_window(&unit).ok_or_else(stale)?;
            copy_pin_into_target_pin(app, source, hwnd, pt)
        }
        Cmd::Link(pt) => {
            let Some((target, canvas)) = resolve_pin_drop_target(app, hwnd, pt) else {
                return Ok(());
            };
            link_pin_into_target_pin(app, hwnd, target, canvas.then_some(pt))
        }
        Cmd::Unlink(ids) => unlink_for_pin_or_layers(app, hwnd, ids),
        Cmd::Import(paths, pt) => payload::import(app, hwnd, paths, pt),
        Cmd::ImportReady(p, pt) => paste_layer_payload_into_pin(app, hwnd, &p, pt),
        Cmd::ExtractNodes {
            nodes,
            remove_source,
        } => payload::extract(app, hwnd, &nodes, remove_source),
        Cmd::MergeSelected(nodes) => merge::merge_selected(app, hwnd, &nodes),
        Cmd::MergeAll => merge::merge_all(app, hwnd),
        Cmd::DeleteNodes(nodes) => merge::delete_nodes(app, hwnd, &nodes),
        Cmd::LayerEdit { layer_id, edit } => run_single_layer_edit(app, hwnd, layer_id, edit),
        Cmd::MoveScene(source, target, zone) => {
            run_move_scene_node(app, hwnd, source, target, zone)
        }
    }
}

#[inline(never)]
unsafe fn apply_panel_action(
    app: &mut Application,
    hwnd: HWND,
    frozen: Frozen,
    action: Action,
) -> Result<()> {
    let d = document(app, hwnd)?;
    if !frozen.stamp.matches(&d.state.canvas.borrow().editor) {
        return Err(stale());
    }
    match action {
        Action::Undo | Action::Redo => history::step(app, hwnd, matches!(action, Action::Redo)),
        Action::Ai(_) => ai(app, hwnd),
        Action::Drop { point, copy, layer } => {
            transfer::drop_layer(app, hwnd, frozen, point, copy, layer)
        }
        Action::Edit(edit @ (Edit::Select(_) | Edit::Rename(_) | Edit::ToggleLock))
            if d.state.canvas.borrow().editor.pin_layers().is_some() =>
        {
            let out = d
                .state
                .canvas
                .borrow_mut()
                .editor
                .edit_pin_metadata(edit)
                .map_err(failure);
            if out.is_ok() {
                let _ = crate::desktop::pin_window::stationary::refresh(hwnd, &d.state);
                crate::desktop::tool_panel::refresh(hwnd);
            }
            out
        }
        Action::Edit(edit) => worker::run(d, move |stop| {
            let stack = frozen.stack.edited(edit).map_err(failure)?;
            worker::compose(frozen.stamp, stack, stop)
        })
        .and_then(|plan| apply(app, hwnd, plan)),
        Action::Paste | Action::Import => {
            worker::import(d, frozen, matches!(action, Action::Paste))
                .and_then(|plan| plan.map_or(Ok(()), |plan| apply(app, hwnd, plan)))
        }
    }
}

pub(super) unsafe fn open(app: &mut Application, hwnd: HWND, command: usize) -> Result<()> {
    if command == AI {
        return ai(app, hwnd);
    }
    if command == LAYERS {
        let d = document(app, hwnd)?;
        return crate::desktop::pin_settings::open_layers(hwnd, &d.state);
    }
    let mut panel = Panel::default();
    loop {
        let d = document(app, hwnd)?;
        let frozen = Frozen::capture(d)?;
        let (undo, redo) = d.state.canvas.borrow().editor.history_state();
        let action = {
            let _guard = file_dialog::Guard::begin(&d.state.file_dialog).ok_or_else(stale)?;
            panel.show(hwnd, &frozen.stack, &frozen.preview, undo, redo)
        };
        let Some(action) = action else { return Ok(()) };
        let result = apply_panel_action(app, hwnd, frozen, action);
        if !app
            .documents
            .iter()
            .any(|d| d.window.0 == hwnd && d.is_alive())
        {
            return result;
        }
        if let Err(error) = result {
            if error.code() == E_ABORT {
                return Err(error);
            }
            modal_message::show(
                Some(hwnd),
                error.message().to_string(),
                tr("pin-layers-title"),
                MB_OK | MB_ICONWARNING,
            );
        }
    }
}

fn candidate_stack(result: Candidate) -> Result<LayerStack> {
    let expected = match result.kind {
        Kind::Layers => 2..=6,
        Kind::ExtractAndFill => 2..=2,
        _ => 1..=1,
    };
    if !expected.contains(&result.images.len()) {
        return Err(failure(LayerError::Invalid));
    }
    let mut layers = Vec::new();
    for (index, pixels) in result.images.into_iter().enumerate() {
        let mut plane = Plane {
            size: result.size,
            offset: (0, 0),
            pixels,
        };
        if index > 0 {
            plane = plane.trimmed().map_err(failure)?
        }
        let name = if index == 0 && matches!(result.kind, Kind::Layers | Kind::ExtractAndFill) {
            tr("pin-layer-background").to_owned()
        } else {
            format!("{} {}", tr("pin-ai-layer"), index + 1)
        };
        layers.push(Layer::new(index as u64 + 1, name, plane));
    }
    let stack = LayerStack {
        size: result.size,
        selected: layers.len() as u64,
        layers,
    };
    stack.validate().map_err(failure)?;
    Ok(stack)
}

pub(in crate::desktop) unsafe fn commit_spatial_in_place_with_cleanup(
    app: &mut Application,
    hwnd: HWND,
    stamp: DocumentStamp,
    result: Candidate,
    cleanup: &crate::ai_flow_scene::FlowCleanup,
) -> Result<()> {
    let d = document(app, hwnd)?;
    let plan = worker::run(d, move |stop| {
        worker::compose(stamp, candidate_stack(result)?, stop)
    })?;
    let d = document(app, hwnd)?;
    let s = &d.state;
    let translated = {
        let mut c = s.canvas.borrow_mut();
        let translated = cleanup.consume_translation_overlay || c.translation.is_some();
        let plan =
            plan.preserving_annotations_excluding(&c.editor, &cleanup.consume_annotation_ids);
        if !c.editor.commit_pin_layers(plan) {
            return Err(stale());
        }
        crate::desktop::pin_settings::adopt_layer_document(s, c.editor.document_stamp());
        translated
    };
    if translated {
        if let Err(e) = crate::desktop::extension_overlay::sync(hwnd, s) {
            eprintln!("native-ai-translation: {e}");
        }
        s.canvas.borrow_mut().translation = None;
        crate::desktop::translation_hud::refresh(hwnd, s);
        if let Err(e) = crate::desktop::pin_window::stationary::refresh(hwnd, s) {
            eprintln!("native-ai-stationary: {e}");
        }
    }
    refresh(d);
    Ok(())
}

pub(in crate::desktop) unsafe fn commit_spatial_new_pin(
    app: &mut Application,
    hwnd: HWND,
    stamp: DocumentStamp,
    result: Candidate,
) -> Result<HWND> {
    let d = document(app, hwnd)?;
    let plan = worker::run(d, move |stop| {
        worker::compose(stamp, candidate_stack(result)?, stop)
    })?;
    transfer::new_candidate(app, hwnd, plan)?;
    app.documents.last().map(|d| d.window.0).ok_or_else(stale)
}

unsafe fn ai(app: &mut Application, hwnd: HWND) -> Result<()> {
    let d = document(app, hwnd)?;
    crate::desktop::pin_ai_spatial::open_panel(hwnd, &d.state)
}
