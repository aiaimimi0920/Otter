//! All editable transfers share one bounded candidate path, independent of Shell and clipboard handles.
use super::*;
use crate::{
    desktop::{clipboard, export::style::Snapshot, translation_layer},
    editor::scene_tree::{LayerClipboardPayload as Payload, SceneNodeId as Node},
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub(super) fn snapshot(state: &State) -> Result<(DocumentStamp, Editor)> {
    let c = state.canvas.try_borrow().map_err(|_| stale())?;
    if c.editor.draft().is_some() || translation_layer::visible(&c, None).is_some() {
        return Err(stale());
    }
    Ok((c.editor.document_stamp(), c.editor.session_snapshot()))
}

pub(in crate::desktop) fn capture_layer_payload(state: &State, nodes: &[Node]) -> Result<Payload> {
    if !egress::eligible(state) {
        return Err(stale());
    }
    let mut c = state.canvas.try_borrow_mut().map_err(|_| stale())?;
    if translation_layer::visible(&c, None).is_some() {
        return Err(stale());
    }
    c.editor
        .capture_scene_payload(nodes, tr("pin-layer-base"))
        .map_err(failure)
}

fn prepare(
    stamp: DocumentStamp,
    editor: Editor,
    stack: LayerStack,
    stop: &AtomicBool,
) -> Result<Prepared> {
    Prepared::scene(stamp, editor, stack, crate::blur::cancel_check(stop)).map_err(failure)
}

pub(super) unsafe fn commit(app: &Application, hwnd: HWND, plan: Prepared) -> Result<()> {
    let d = document(app, hwnd)?;
    {
        let mut c = d.state.canvas.borrow_mut();
        if !c.editor.commit_pin_layers(plan) {
            return Err(stale());
        }
        crate::desktop::pin_settings::adopt_layer_document(&d.state, c.editor.document_stamp());
    }
    refresh(d);
    Ok(())
}

#[inline(never)]
pub(super) unsafe fn extract(
    app: &mut Application,
    hwnd: HWND,
    nodes: &[Node],
    remove: bool,
) -> Result<()> {
    transfer::capacity(app)?;
    let d = document(app, hwnd)?;
    let payload = capture_layer_payload(&d.state, nodes)?;
    let (stamp, mut original) = snapshot(&d.state)?;
    let (left, right) = worker::run(d, move |stop| {
        let base = tr("pin-layer-base");
        let left = if remove {
            let stack = original
                .remove_scene_payload(&payload, base)
                .map_err(failure)?;
            Some(prepare(stamp.clone(), original, stack, stop)?)
        } else {
            None
        };
        let (editor, stack) = payload.standalone(base).map_err(failure)?;
        Ok((left, prepare(stamp, editor, stack, stop)?))
    })?;
    if left.is_none() {
        return transfer::new_candidate(app, hwnd, right);
    }
    let r = right.preview();
    let state = State::new(
        Some(Image {
            width: r.size.0,
            height: r.size.1,
            pixels: r.base.clone(),
        }),
        true,
    )?;
    let staged = app.prepare_window(state, true)?;
    let right = right
        .bind_new_window(&staged.state.canvas.borrow().editor)
        .map_err(failure)?;
    transfer::publish_transfer(app, hwnd, staged, left, right)
}

pub(in crate::desktop) unsafe fn resolve_pin_drop_target(
    app: &Application,
    exclude_hwnd: HWND,
    screen_pt: POINT,
) -> Option<(HWND, bool)> {
    let hit = WindowFromPoint(screen_pt);
    if hit.is_invalid() {
        return None;
    }
    for d in &app.documents {
        let h = d.window.0;
        if h == exclude_hwnd || !d.is_alive() {
            continue;
        }
        let panel = d
            .state
            .pin_settings
            .try_borrow()
            .is_ok_and(|s| s.contains_panel(hit));
        if (panel || h == hit || IsChild(h, hit).as_bool()) && document(app, h).is_ok() {
            return Some((h, !panel));
        }
    }
    None
}

pub(in crate::desktop) unsafe fn copy_selected_nodes_to_drop_point(
    app: &mut Application,
    owner: HWND,
    nodes: &[Node],
    screen_pt: POINT,
) -> Result<()> {
    let Some((h, canvas)) = resolve_pin_drop_target(app, owner, screen_pt) else {
        return Ok(());
    };
    let p = capture_layer_payload(&document(app, owner)?.state, nodes)?;
    paste_layer_payload_into_pin(app, h, &p, canvas.then_some(screen_pt))
}

pub(in crate::desktop) unsafe fn copy_pin_into_target_pin(
    app: &mut Application,
    source_hwnd: HWND,
    target_hwnd: HWND,
    drop_pt: Option<POINT>,
) -> Result<()> {
    if source_hwnd == target_hwnd {
        return Err(stale());
    }
    let p = capture_layer_payload(&document(app, source_hwnd)?.state, &[Node::Root])?;
    paste_layer_payload_into_pin(app, target_hwnd, &p, drop_pt)
}

pub(in crate::desktop) fn paste_layer_payload_into_pin(
    app: &mut Application,
    target_hwnd: HWND,
    payload: &Payload,
    drop_screen_pt: Option<POINT>,
) -> Result<()> {
    paste_at(app, target_hwnd, payload, drop_screen_pt, Node::Root)
}

#[inline(never)]
pub(super) fn paste_at(
    app: &Application,
    target_hwnd: HWND,
    payload: &Payload,
    drop_screen_pt: Option<POINT>,
    parent: Node,
) -> Result<()> {
    // Application and its windows are owned by this UI thread. Validate membership before using the handle.
    unsafe {
        let d = document(app, target_hwnd)?;
        let (stamp, mut editor) = snapshot(&d.state)?;
        let mut stack = editor.scene_stack(tr("pin-layer-base")).map_err(failure)?;
        let delta = preview::placement(target_hwnd, &d.state, stack.size, payload, drop_screen_pt)?;
        let payload = payload.clone();
        let plan = worker::run(d, move |stop| {
            payload
                .append_into(&mut editor, &mut stack, delta, parent)
                .map_err(failure)?;
            prepare(stamp, editor, stack, stop)
        })?;
        commit(app, target_hwnd, plan)
    }
}

unsafe fn target_center(
    d: &DocumentWindow,
    size: (u32, u32),
    pt: Option<POINT>,
) -> Result<(i32, i32)> {
    match pt {
        Some(p) => transfer::placement(d, p, size, (0, 0)),
        None => Ok((size.0 as i32 / 2, size.1 as i32 / 2)),
    }
}

#[inline(never)]
pub(super) unsafe fn import(
    app: &mut Application,
    hwnd: HWND,
    paths: Vec<PathBuf>,
    pt: Option<POINT>,
) -> Result<()> {
    let d = document(app, hwnd)?;
    let (stamp, mut editor) = snapshot(&d.state)?;
    let mut stack = editor.scene_stack(tr("pin-layer-base")).map_err(failure)?;
    if paths.is_empty()
        || paths.len() > crate::desktop::open_job::MAX_BATCH
        || paths.len() + stack.layers.len() > otter_runtime::pin_layers::MAX_LAYERS
    {
        return Err(failure(LayerError::Budget));
    }
    let center = target_center(d, stack.size, pt)?;
    let plan = worker::run(d, move |stop| {
        let p = decode(paths, stop)?;
        p.append(&mut editor, &mut stack, center).map_err(failure)?;
        prepare(stamp, editor, stack, stop)
    })?;
    commit(app, hwnd, plan)
}

pub(in crate::desktop) fn decode(paths: Vec<PathBuf>, stop: &AtomicBool) -> Result<Payload> {
    let _apt = crate::desktop::Apartment::new()?;
    let mut layers = Vec::new();
    for path in paths {
        let name: String = path
            .file_stem()
            .ok_or_else(stale)?
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .take(128)
            .collect();
        let image = Image::open_with_cancel(&path, &crate::blur::cancel_check(stop))?;
        let plane = Plane {
            size: (image.width, image.height),
            pixels: image.pixels,
            offset: (-(image.width as i32 / 2), -(image.height as i32 / 2)),
        };
        layers.push(Layer::new(layers.len() as u64 + 1, name, plane));
    }
    // All imports are individually centered about the same target pixel.
    Ok(Payload::from_images((0, 0), layers))
}

#[inline(never)]
pub(super) unsafe fn copy_clipboard(app: &Application, hwnd: HWND, nodes: &[Node]) -> Result<()> {
    let seq = windows::Win32::System::DataExchange::GetClipboardSequenceNumber();
    copy_with_publisher(app, hwnd, nodes, |formats| {
        clipboard::copy_formats_checked(hwnd, formats, &[], Some(seq), &mut None)
    })
}

pub(super) unsafe fn copy_with_publisher(
    app: &Application,
    hwnd: HWND,
    nodes: &[Node],
    publish: impl FnOnce(&crate::desktop::clipboard_bitmap::Payload) -> Result<clipboard::Attempt>,
) -> Result<()> {
    let d = document(app, hwnd)?;
    let payload = Arc::new(super::capture_layer_payload(&d.state, nodes)?);
    let p = payload.clone();
    let (stamp, style) = {
        let c = d.state.canvas.borrow();
        (
            c.editor.document_stamp(),
            Snapshot::capture_output(&c, None),
        )
    };
    let source = stamp.clone();
    let formats = worker::run(d, move |stop| {
        let (editor, stack) = p.standalone(tr("pin-layer-base")).map_err(failure)?;
        let editor = prepare(source, editor, stack, stop)?.into_new_document();
        let r = editor.layers().ok_or_else(stale)?;
        let image = Image {
            width: r.size.0,
            height: r.size.1,
            pixels: r.base.clone(),
        };
        style.clipboard_cancellable(&image, &editor.export_snapshot(), 1., stop)
    })?;
    let d = document(app, hwnd)?;
    if !stamp.matches(&d.state.canvas.borrow().editor) {
        return Err(stale());
    }
    match publish(&formats)? {
        clipboard::Attempt::Finished(Some(n)) => d
            .state
            .editable_clipboard
            .borrow_mut()
            .publish_layers(n, payload),
        clipboard::Attempt::Finished(None) => return Err(stale()),
        clipboard::Attempt::Busy(e) => return Err(e),
    }
    Ok(())
}
