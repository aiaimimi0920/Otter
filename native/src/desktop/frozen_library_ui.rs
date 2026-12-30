//! Window-shared read-only library provenance and single-slot requests; no image preparation in window callbacks/menu pumps.
use super::*;
use crate::{session_library::Kind, session_source::Source, workspace_id::UnitId};
#[derive(Default)]
pub(super) struct View {
    pub menu: Option<super::context_menu::Pending>,
    pub source: Option<Source>,
    pub busy: bool,
    pub request: Option<Request>,
    pub batch: std::collections::VecDeque<Request>,
    pub restored_origins: Vec<[i32; 2]>,
    pub reference: Option<super::reference_ui::Request>,
    pub configure_recycle: Option<UnitId>,
    pub preferences_page: super::preferences_dialog::Page,
    pub preferences_anchor: Option<POINT>,
    pub workers: super::popup_menu::Workers,
}
#[derive(Clone)]
pub(super) struct Choice {
    pub remove: bool,
    pub source: Source,
    pub kind: Kind,
    pub entry_id: String,
}
pub(super) struct Request {
    pub choice: Choice,
    pub origin: UnitId,
    pub target: popup_menu::target::MenuTarget,
    pub point: POINT,
}
impl View {
    // Only the published append may advance its own queue. A new session or an
    // unrelated write must never make a selection valid against replacement IDs.
    pub fn appended(&mut self, prior: &Source, retained: &Source) {
        if self.request.is_some() || self.batch.is_empty() {
            return;
        }
        if self
            .source
            .as_ref()
            .is_some_and(|s| s.same_storage(retained))
            && self
                .batch
                .iter()
                .all(|r| !r.choice.remove && r.choice.source.same_storage(prior))
        {
            for request in &mut self.batch {
                request.choice.source = retained.clone();
            }
        } else {
            self.batch.clear();
        }
    }
}
pub(super) unsafe fn enqueue_batch(
    hwnd: HWND,
    state: &State,
    rows: Vec<Choice>,
    point: POINT,
) -> Result<()> {
    if rows.len() > open_job::MAX_BATCH || state.frozen_library.borrow().request.is_some() {
        return Ok(());
    }
    let mut rows = rows.into_iter();
    let Some(first) = rows.next() else {
        return Ok(());
    };
    if first.remove
        || rows.as_slice().iter().any(|row| {
            row.remove
                || !row.source.same_storage(&first.source)
                || std::mem::discriminant(&row.kind) != std::mem::discriminant(&first.kind)
        })
    {
        return Err(E_INVALIDARG.into());
    }
    enqueue(hwnd, state, first, point)?;
    let mut view = state.frozen_library.borrow_mut();
    if view.request.is_some() {
        view.batch.extend(rows.map(|choice| Request {
            choice,
            origin: state.unit_id.clone(),
            target: popup_menu::target::MenuTarget::capture(&state.canvas.borrow()),
            point,
        }));
    }
    Ok(())
}
pub(super) unsafe fn enqueue(
    hwnd: HWND,
    state: &State,
    choice: Choice,
    point: POINT,
) -> Result<()> {
    if !IsWindow(Some(hwnd)).as_bool() || state.file_dialog.get() {
        return Ok(());
    }
    let mut view = state.frozen_library.borrow_mut();
    if view.busy
        || view.request.is_some()
        || !view.batch.is_empty()
        || view.reference.is_some()
        || view.configure_recycle.is_some()
        || view
            .source
            .as_ref()
            .is_none_or(|source| !source.same_storage(&choice.source))
    {
        return Ok(());
    }
    view.restored_origins.clear();
    view.request = Some(Request {
        choice,
        origin: state.unit_id.clone(),
        target: popup_menu::target::MenuTarget::capture(&state.canvas.borrow()),
        point,
    });
    // PostMessage dispatches no messages; failure retracts this single-slot request without leaving deferred execution.
    if let Err(error) = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) {
        view.request = None;
        return Err(error);
    }
    Ok(())
}
