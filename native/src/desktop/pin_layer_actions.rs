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
#[path = "pin_layer_transfer.rs"]
mod transfer;
#[path = "pin_layer_worker.rs"]
mod worker;
pub(super) use history::Detached;

pub(in crate::desktop) const LAYERS: usize = 0x24b0;
pub(in crate::desktop) const AI: usize = 0x24b1;
pub(super) fn handles(id: usize) -> bool {
    matches!(id, LAYERS | AI)
}
fn stale() -> Error {
    Error::new(E_ABORT, tr("pin-layer-conflict"))
}
fn failure(e: LayerError) -> Error {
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
            let stack = match c.editor.pin_layers() {
                Some(stack) => stack.clone(),
                None => {
                    LayerStack::from_base(r.size, r.base.clone(), tr("pin-layer-base").to_owned())
                        .map_err(failure)?
                }
            };
            return Ok(Self {
                stamp,
                stack,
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
        let stack = LayerStack::from_base(
            (image.width, image.height),
            image.pixels.clone(),
            tr("pin-layer-base").to_owned(),
        )
        .map_err(failure)?;
        Ok(Self {
            stamp,
            stack,
            preview: image.pixels,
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

pub(super) unsafe fn open(app: &mut Application, hwnd: HWND, command: usize) -> Result<()> {
    if command == AI {
        return ai(app, hwnd, None);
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
        let d = document(app, hwnd)?;
        if !frozen.stamp.matches(&d.state.canvas.borrow().editor) {
            return Err(stale());
        }
        let result = match action {
            Action::Undo | Action::Redo => history::step(app, hwnd, matches!(action, Action::Redo)),
            Action::Ai(mask) => ai(app, hwnd, mask),
            Action::Drop { point, copy, layer } => {
                transfer::drop_layer(app, hwnd, frozen, point, copy, layer)
            }
            Action::Edit(edit @ (Edit::Select(_) | Edit::Rename(_) | Edit::ToggleLock))
                if d.state.canvas.borrow().editor.pin_layers().is_some() =>
            {
                d.state
                    .canvas
                    .borrow_mut()
                    .editor
                    .edit_pin_metadata(edit)
                    .map_err(failure)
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
        };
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
        Kind::Layers => 3..=6,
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

unsafe fn ai(app: &mut Application, hwnd: HWND, mask: Option<Pixels>) -> Result<()> {
    let stamp = document(app, hwnd)?
        .state
        .canvas
        .borrow()
        .editor
        .document_stamp();
    let Some(result) = super::pin_ai_dialog::show(app, hwnd, mask)? else {
        return Ok(());
    };
    let d = document(app, hwnd)?;
    let copy = result.new_pin || result.kind == Kind::Extract;
    let plan = worker::run(d, move |stop| {
        worker::compose(stamp, candidate_stack(result)?, stop)
    })?;
    if copy {
        transfer::new_candidate(app, hwnd, plan)
    } else {
        apply(app, hwnd, plan)
    }
}
