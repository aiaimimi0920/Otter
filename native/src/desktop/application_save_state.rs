//! Post-save change credentials: retain only lightweight model identities/versions and geometry, not pixels or complete Editor snapshots.
use super::*;
use crate::{
    editor::DocumentStamp,
    workspace::{GroupStamp, TopologyStamp},
    workspace_id::UnitId,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    Unsaved,
    Unchanged,
    Changed,
}
pub(super) struct Stamp {
    live_snapshot: bool,
    live: Option<save_snapshot::LiveStamp>,
    space: Option<((i32, i32), f64)>,
    topology: TopologyStamp,
    appearance: crate::workspace::ports::AppearanceStamp,
    groups: GroupStamp,
    documents: Vec<Document>,
}
struct Document {
    extensions: crate::desktop::extension_document::Stamp,
    unit: UnitId,
    editor: DocumentStamp,
    output: crate::desktop::loom_result_state::OutputStamp,
    configuration: crate::desktop::configuration_stamp::Stamp,
    projection_edit: Option<crate::desktop::projection_edit_workspace::Stamp>,
    rect: RECT,
    dpi: u32,
    presentation: Presentation,
}
#[derive(PartialEq)]
struct Presentation {
    node_settings: crate::unit_node_settings::Settings,
    viewport: crate::viewport::Viewport,
    pinned: bool,
    pin_locked: bool,
    normal_opacity: f32,
    mini_opacity: f32,
    frame_style: crate::pin_frame_style::Style,
    mini: Option<(crate::session_minified::Views, crate::crop_geometry::Size)>,
    restore: Option<crate::minified_transition::Transition>,
    art: bool,
}
impl Presentation {
    fn capture(state: &State) -> Self {
        let canvas = state.canvas.borrow();
        Self {
            node_settings: state.node_settings.get(),
            viewport: canvas.viewport,
            pinned: canvas.pinned,
            pin_locked: state.pin_locked.get(),
            normal_opacity: canvas.normal_opacity,
            mini_opacity: canvas.minified_opacity,
            frame_style: canvas.frame_style,
            mini: canvas.minified.as_ref().map(|value| value.geometry()),
            restore: canvas.minified_restore,
            art: state.is_art(),
        }
    }
}
impl Stamp {
    pub(super) unsafe fn capture(app: &Application) -> Result<Self> {
        let mut documents = Vec::with_capacity(app.documents.len());
        for doc in &app.documents {
            if !doc.is_alive() {
                return Err(Error::new(E_ABORT, "Cannot mark closed workspace saved"));
            }
            let mut rect = RECT::default();
            GetWindowRect(doc.window.0, &mut rect)?;
            let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(doc.window.0);
            if dpi == 0 {
                return Err(Error::new(E_ABORT, "Cannot capture saved window DPI"));
            }
            documents.push(Document::capture(&doc.state, rect, dpi));
        }
        Ok(Self::with_documents(app, documents, None))
    }
    /// The receipt has just verified this geometry and document order on the UI thread.
    pub(super) fn from_verified_geometry(
        app: &Application,
        geometry: impl Iterator<Item = (RECT, u32)>,
        live: save_snapshot::LiveStamp,
    ) -> Self {
        let documents = app
            .documents
            .iter()
            .zip(geometry)
            .map(|(doc, (rect, dpi))| Document::capture(&doc.state, rect, dpi))
            .collect();
        Self::with_documents(app, documents, Some(live))
    }
    fn with_documents(
        app: &Application,
        documents: Vec<Document>,
        live: Option<save_snapshot::LiveStamp>,
    ) -> Self {
        Self {
            live_snapshot: has_live(app),
            live,
            space: space(app),
            topology: app.workspace.topology_stamp(),
            appearance: app.workspace.appearance_stamp(),
            groups: app.workspace.group_stamp(),
            documents,
        }
    }
    pub(super) unsafe fn matches(&self, app: &Application) -> bool {
        // Manual dirty semantics are unchanged: a point-in-time snapshot cannot mark continuous Live permanently clean.
        self.matches_with_restore(app, |_, _, _, _| true)
    }
    pub(super) unsafe fn matches_automatic(&self, app: &Application) -> bool {
        self.live_snapshot == has_live(app)
            && (!self.live_snapshot || self.live.as_ref().is_some_and(|live| live.matches(app)))
            && self.matches_model(app)
    }
    pub(super) unsafe fn matches_model(&self, app: &Application) -> bool {
        self.matches_model_with(app, |_, _, _, _| true)
    }
    /// Share physical-window observations within this message-loop turn; do not cache geometry or DPI across messages.
    pub(super) unsafe fn matches_with_restore(
        &self,
        app: &Application,
        check: impl FnMut(usize, &DocumentWindow, RECT, u32) -> bool,
    ) -> bool {
        !self.live_snapshot && !has_live(app) && self.matches_model_with(app, check)
    }
    unsafe fn matches_model_with(
        &self,
        app: &Application,
        mut check: impl FnMut(usize, &DocumentWindow, RECT, u32) -> bool,
    ) -> bool {
        self.space == space(app)
            && self.topology.matches(&app.workspace)
            && self.appearance.matches(&app.workspace)
            && self.groups.matches(&app.workspace)
            && self.documents.len() == app.documents.len()
            && self
                .documents
                .iter()
                .zip(&app.documents)
                .enumerate()
                .all(|(index, (saved, doc))| {
                    saved
                        .match_observation(doc)
                        .is_some_and(|(rect, dpi)| check(index, doc, rect, dpi))
                })
    }
}
impl Document {
    fn capture(state: &State, rect: RECT, dpi: u32) -> Self {
        Self {
            extensions: state.extension_document.borrow().stamp(),
            unit: state.unit_id.clone(),
            editor: state.canvas.borrow().editor.document_stamp(),
            output: state.execution_results.borrow().output_stamp(),
            configuration: crate::desktop::configuration_stamp::Stamp::capture(state),
            projection_edit: crate::desktop::projection_edit_workspace::stamp(
                state.projection_edit.borrow().as_ref(),
            ),
            rect,
            dpi,
            presentation: Presentation::capture(state),
        }
    }
    unsafe fn match_observation(&self, doc: &DocumentWindow) -> Option<(RECT, u32)> {
        let state = &doc.state;
        if self.unit != state.unit_id
            || !self.extensions.matches(&state.extension_document.borrow())
            || pending_edits(state)
            || !doc.is_alive()
        {
            return None;
        }
        let mut rect = RECT::default();
        if GetWindowRect(doc.window.0, &mut rect).is_err() || rect != self.rect {
            return None;
        }
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(doc.window.0);
        (self.dpi == dpi
            && self.editor.matches(&state.canvas.borrow().editor)
            // Committed ports are independent of Editor; previews/progress neither advance this identity nor retain the full image.
            && self.output.matches(&state.execution_results.borrow())
            && self.configuration.matches(state)
            && self.projection_edit == crate::desktop::projection_edit_workspace::stamp(state.projection_edit.borrow().as_ref())
            && self.presentation == Presentation::capture(state))
            .then_some((rect, dpi))
    }
}
pub(super) fn has_live(app: &Application) -> bool {
    app.live_sessions
        .iter()
        .any(|session| session.belongs_to(&app.workspace))
}
fn pending_edits(state: &State) -> bool {
    let canvas = state.canvas.borrow();
    crate::desktop::group_lock::editing_busy(state)
        || canvas.editor.draft().is_some()
        || canvas.crop_drag.is_some()
        || canvas.crop_pending.is_some()
        || canvas.path_drag.is_some()
        || canvas.rotation_drag.is_some()
        || canvas.scale_drag.is_some()
        || canvas.opacity_drag.is_some()
        || canvas.layer_canvas_drag.is_some()
        || canvas.layer_edit_pending.is_some()
        || canvas.scale_pending.is_some()
        || canvas.selection_drag.is_some()
        || canvas.selection_effect_preview.is_some()
        || !canvas.group_preview.is_empty()
        || canvas.erase_gesture.is_some()
        || canvas.erase_pending.is_some()
}
impl Application {
    /// Establish the baseline for an ordinary file import only after installing coordinate context; recovery copies still require save-as.
    pub(super) unsafe fn record_loaded_save_state(&mut self) {
        self.saved_state = if self
            .restored_session
            .as_ref()
            .is_some_and(|record| record.saved_path.is_some() && record.space.is_some())
        {
            Stamp::capture(self).ok()
        } else {
            None
        };
    }
    /// Query on demand without persistent polling; this detects version changes, not automatic cleanliness when undo restores equal content.
    pub(super) unsafe fn save_status(&self) -> Status {
        match &self.saved_state {
            None => Status::Unsaved,
            Some(saved) if saved.matches(self) => Status::Unchanged,
            Some(_) => Status::Changed,
        }
    }
}

fn space(app: &Application) -> Option<((i32, i32), f64)> {
    app.restored_session
        .as_ref()?
        .space
        .map(|value| (value.origin, value.scale))
}

#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
pub(super) unsafe fn verify(app: &mut Application) -> Result<()> {
    if app.save_status() != Status::Unchanged {
        return Err(Error::new(
            E_FAIL,
            "Successful save was not marked unchanged",
        ));
    }
    let original_space = app.restored_session.as_ref().unwrap().space;
    app.restored_session.as_mut().unwrap().space = None;
    let space_changed = app.save_status() == Status::Changed;
    app.restored_session.as_mut().unwrap().space = original_space;
    if !space_changed || app.save_status() != Status::Unchanged {
        return Err(Error::new(
            E_FAIL,
            "Saved coordinate space change was not tracked",
        ));
    }
    let document = &app.documents[0];
    let modal = document.state.file_dialog.replace(true);
    let hotkey = app.hotkey_enabled.get();
    app.hotkey_enabled.set(!hotkey);
    let transient_unchanged = app.save_status() == Status::Unchanged;
    app.hotkey_enabled.set(hotkey);
    document.state.file_dialog.set(modal);
    if !transient_unchanged {
        return Err(Error::new(
            E_FAIL,
            "Non-persistent modal/hotkey state dirtied saved workspace",
        ));
    }
    let opacity = document.state.canvas.borrow().normal_opacity;
    document.state.canvas.borrow_mut().normal_opacity = if opacity == 0.5 { 0.6 } else { 0.5 };
    let changed = app.save_status() == Status::Changed;
    document.state.canvas.borrow_mut().normal_opacity = opacity;
    if !changed || app.save_status() != Status::Unchanged {
        return Err(Error::new(
            E_FAIL,
            "Saved presentation change was not tracked",
        ));
    }
    let began = document
        .state
        .canvas
        .borrow_mut()
        .editor
        .begin(
            crate::editor::Tool::Line,
            crate::viewport::Point { x: 1.0, y: 1.0 },
        )
        .map_err(|_| Error::new(E_FAIL, "Cannot prepare saved state draft fixture"))?;
    let draft_changed = app.save_status() == Status::Changed;
    document.state.canvas.borrow_mut().editor.cancel();
    if !began || !draft_changed || app.save_status() != Status::Unchanged {
        return Err(Error::new(
            E_FAIL,
            "Uncommitted draft state was not tracked",
        ));
    }
    println!("native-save-state-smoke: committed-unchanged=true presentation-tracked=true transient-ignored=true draft-tracked=true space-tracked=true");
    Ok(())
}
