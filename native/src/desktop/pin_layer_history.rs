//! Two-document history admission lives at the workspace owner. A detached window is retired
//! on undo, not left as a hidden serializable pin. Redo stages a fresh HWND before swapping.
use super::*;
use crate::{desktop::pin_settings_history, pin_geometry::PinRect, workspace_id::UnitId};

pub(in crate::desktop::application) struct Detached {
    pub(super) owner: UnitId,
    pub(super) child: UnitId,
    pub(super) marker: std::sync::Weak<()>,
    pub(super) parked: Option<(Editor, Image, PinRect)>,
}

impl Application {
    pub(in crate::desktop::application) unsafe fn process_layer_history(&mut self) {
        preview::flush(self);
        if let Some((hwnd, cmd)) = self.documents.iter().find_map(|d| {
            d.state
                .pin_settings
                .try_borrow_mut()
                .ok()?
                .pending_layer_cmd
                .take()
                .map(|cmd| (d.window.0, cmd))
        }) {
            if let Err(e) = super::execute_tree_command(self, hwnd, cmd) {
                if self
                    .documents
                    .iter()
                    .any(|d| d.window.0 == hwnd && d.is_alive())
                {
                    modal_message::show(
                        Some(hwnd),
                        e.message().to_string(),
                        tr("pin-layers-title"),
                        MB_OK | MB_ICONWARNING,
                    );
                }
            }
        }
        if let Some((hwnd, redo)) = self.documents.iter().find_map(|d| {
            d.state
                .layer_history_step
                .take()
                .map(|redo| (d.window.0, redo))
        }) {
            if let Err(e) = step(self, hwnd, redo) {
                if self
                    .documents
                    .iter()
                    .any(|d| d.window.0 == hwnd && d.is_alive())
                {
                    modal_message::show(
                        Some(hwnd),
                        e.message().to_string(),
                        tr("pin-layers-title"),
                        MB_OK | MB_ICONWARNING,
                    );
                }
            }
        }
        // Losing a redo branch, the owning document or the workspace drops its leased pixels.
        links::sync_source_links(self);
        self.detached_layers.retain(|record| {
            self.documents.iter().any(|d| {
                d.state.unit_id == record.owner
                    && d.state
                        .canvas
                        .borrow()
                        .editor
                        .retains_layer_pair(&record.marker)
            })
        });
    }
}

pub(super) unsafe fn step(app: &mut Application, hwnd: HWND, redo: bool) -> Result<()> {
    let source = document(app, hwnd)?;
    let marker = source.state.canvas.borrow().editor.layer_pair_marker(redo);
    let Some(marker) = marker else {
        if pin_settings_history::step(hwnd, &source.state, redo)? {
            refresh(source);
        }
        return Ok(());
    };
    if let Some(index) = app
        .detached_layers
        .iter()
        .position(|d| d.marker.ptr_eq(&marker))
    {
        return if redo {
            reopen(app, index)
        } else {
            retire(app, index)
        };
    }
    let peer = app
        .documents
        .iter()
        .find(|peer| {
            peer.window.0 != hwnd
                && source
                    .state
                    .canvas
                    .borrow()
                    .editor
                    .paired_with(&peer.state.canvas.borrow().editor, redo)
        })
        .ok_or_else(stale)?;
    let other = document(app, peer.window.0)?;
    let changed = source
        .state
        .canvas
        .borrow_mut()
        .editor
        .step_pair(&mut other.state.canvas.borrow_mut().editor, redo);
    if !changed {
        return Err(stale());
    }
    refresh(source);
    refresh(other);
    Ok(())
}

unsafe fn retire(app: &mut Application, index: usize) -> Result<()> {
    let record = &app.detached_layers[index];
    let child = &record.child;
    if app.workspace.group_of(child).is_some()
        || app
            .workspace
            .links()
            .iter()
            .any(|e| &e.from_unit == child || &e.to_unit == child)
    {
        return Err(stale());
    }
    let owner = app.source_window(&record.owner).ok_or_else(stale)?;
    let d = document(app, owner)?;
    let child_index = app
        .documents
        .iter()
        .position(|d| &d.state.unit_id == child)
        .ok_or_else(stale)?;
    let other = document(app, app.documents[child_index].window.0)?;
    let frame = pin_settings_history::frame(other.window.0)?;
    let (editor, image) = {
        let mut a = d.state.canvas.try_borrow_mut().map_err(|_| stale())?;
        let mut b = other.state.canvas.try_borrow_mut().map_err(|_| stale())?;
        let image = b.image.clone().ok_or_else(stale)?;
        if !a.editor.step_pair(&mut b.editor, false) {
            return Err(stale());
        }
        (std::mem::take(&mut b.editor), image)
    };
    app.detached_layers[index].parked = Some((editor, image, frame));
    let old = app.documents.remove(child_index);
    app.retired_edits.take_from(&old.state);
    app.retain_workspace_owners();
    app.sync_capture_windows();
    drop(old);
    if let Some(d) = app
        .documents
        .iter()
        .find(|d| d.window.0 == owner && d.is_alive())
    {
        refresh(d);
    }
    Ok(())
}

unsafe fn reopen(app: &mut Application, index: usize) -> Result<()> {
    transfer::capacity(app)?;
    let record = &app.detached_layers[index];
    let owner = app.source_window(&record.owner).ok_or_else(stale)?;
    let (_, image, frame) = record.parked.as_ref().ok_or_else(stale)?;
    let staged = app.prepare_window_at(State::new(Some(image.clone()), true)?, true, *frame)?;
    let canvas = document(app, owner)?.state.canvas.clone();
    let mut a = canvas.try_borrow_mut().map_err(|_| stale())?;
    let mut b = staged.state.canvas.try_borrow_mut().map_err(|_| stale())?;
    let (peer, _, _) = app.detached_layers[index]
        .parked
        .as_ref()
        .ok_or_else(stale)?;
    if !a.editor.paired_with(peer, true) || a.editor.draft().is_some() || peer.draft().is_some() {
        return Err(stale());
    }
    transfer::register(app, &staged)?;
    let record = &mut app.detached_layers[index];
    let (editor, _, _) = record.parked.take().unwrap();
    b.editor = editor;
    assert!(a.editor.step_pair(&mut b.editor, true));
    b.sync_raster_source();
    b.record_applied_frame();
    record.child = staged.state.unit_id.clone();
    drop(a);
    drop(b);
    crate::desktop::tool_panel::refresh(staged.window.0);
    transfer::publish(app, staged);
    if let Some(d) = app
        .documents
        .iter()
        .find(|d| d.window.0 == owner && d.is_alive())
    {
        refresh(d);
    }
    Ok(())
}
