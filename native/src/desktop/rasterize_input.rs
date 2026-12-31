//! Single background rasterization transaction; COM exists only in the worker thread, and receipts commit after version/source-layer identity validation.
use super::{canvas::Canvas, State};
use crate::{
    edit_worker_budget::Permit,
    editor::{Editor, RasterRefreshPlan},
    erase_layers::Layers,
};
use otter_core::unwind::JoinHandle;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, HMENU, MF_ENABLED, MF_GRAYED, MF_STRING,
};
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, PostMessageW, SetTimer, MB_ICONERROR, MB_OK, WM_CLOSE,
};
pub(super) const TIMER: usize = 0x4F58;
pub(super) const SELECTED: usize = 0x1022;
pub(super) const ALL: usize = 0x1023;

struct Request {
    source: Layers,
    revision: u64,
    indices: Vec<usize>,
    refresh: Option<RasterRefreshPlan>,
}
pub(super) struct Job {
    _permit: Permit<'static>,
    request: Request,
    cancel: Arc<AtomicBool>,
    worker: Option<otter_core::unwind::JoinHandle<Result<RasterRefreshPlan, String>>>,
}
impl Job {
    #[cfg(test)]
    pub(super) fn gated(
        source: Layers,
        revision: u64,
        gate: crate::edit_worker_budget::test_gate::Gate,
    ) -> Self {
        let permit = Permit::acquire().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        let worker = otter_core::unwind::spawn_typed_unnamed(move || {
            gate.wait(&signal);
            Err("Rasterization cancelled".into())
        });
        Self {
            _permit: permit,
            request: Request {
                source,
                revision,
                indices: vec![0],
                refresh: None,
            },
            cancel,
            worker: Some(worker),
        }
    }

    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub(super) fn is_finished(&self) -> bool {
        self.worker.as_ref().is_some_and(JoinHandle::is_finished)
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        // Synchronous WIC/D2D calls are uninterruptible; ordinary closing hands off to the application first, and final destruction still reclaims the thread.
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
fn prepare(canvas: &Canvas, selected: bool) -> Option<(Request, Editor)> {
    let indices: Vec<_> = canvas
        .editor
        .rasterizable_indices()
        .filter(|i| !selected || canvas.selected_indices_ref().binary_search(i).is_ok())
        .collect();
    let snapshot = canvas.editor.rasterize_snapshot(&indices).ok()?;
    let refresh = canvas.editor.prepare_rasterize_edit(&indices).ok()??;
    Some((
        Request {
            source: canvas.editor.layers()?.clone(),
            revision: canvas.editor.revision(),
            indices,
            refresh: Some(refresh),
        },
        snapshot,
    ))
}
fn spawn(mut request: Request, snapshot: Editor) -> Result<Job, String> {
    if request.indices.is_empty() {
        return Err("Empty rasterization".into());
    }
    let refresh = request
        .refresh
        .take()
        .ok_or("Missing raster refresh plan")?;
    let permit = Permit::acquire().ok_or("Busy")?;
    let source = request.source.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    let worker = otter_core::unwind::spawn_typed("otter-rasterize", move || {
        if signal.load(Ordering::Acquire) {
            return Err("Rasterization cancelled".into());
        }
        let result =
            super::rasterize::render_snapshot(&source, &snapshot).map_err(|e| e.to_string());
        if signal.load(Ordering::Acquire) {
            Err("Rasterization cancelled".into())
        } else {
            let layers = result?;
            refresh
                .with_candidate(layers)
                .and_then(|plan| plan.compute_atomic(&signal))
                .map_err(|error| format!("{error:?}"))
        }
    })
    .map_err(|e| e.to_string())?;
    Ok(Job {
        _permit: permit,
        request,
        cancel,
        worker: Some(worker),
    })
}
pub(super) unsafe fn start(hwnd: HWND, state: &State, selected: bool) {
    if state.rasterize_job.borrow().is_some()
        || state.erase_job.borrow().is_busy()
        || state.resize_job.borrow().is_busy()
        || state.flip_job.borrow().is_busy()
        || state.crop_job.borrow().is_some()
    {
        return;
    }
    if selected && state.resolved_display.borrow().is_some() {
        return;
    }
    if !super::display_edit::prepare_content(state) {
        return;
    }
    state.canvas.borrow_mut().cancel_gesture();
    let request = prepare(&state.canvas.borrow(), selected);
    let Some((request, snapshot)) = request else {
        return;
    };
    if let Err(error) = submit_with(
        state,
        request,
        snapshot,
        || SetTimer(Some(hwnd), TIMER, 30, None) != 0,
        || {
            let _ = KillTimer(Some(hwnd), TIMER);
        },
    ) {
        report(hwnd, &error);
    }
}
fn submit_with(
    state: &State,
    request: Request,
    snapshot: Editor,
    reserve_timer: impl FnOnce() -> bool,
    cancel_timer: impl FnOnce(),
) -> Result<(), String> {
    if state.rasterize_job.borrow().is_some() {
        return Err("Busy".into());
    }
    // WIC/D2D is uninterruptible; confirm the reclamation timer is available before the thread exists.
    if !reserve_timer() {
        return Err("Cannot schedule rasterization result".into());
    }
    match spawn(request, snapshot) {
        Ok(job) => *state.rasterize_job.borrow_mut() = Some(job),
        Err(error) => {
            cancel_timer();
            return Err(error);
        }
    }
    Ok(())
}
pub(super) fn cancel(state: &State) {
    if let Some(job) = state.rasterize_job.borrow().as_ref() {
        job.cancel();
    }
}
fn accept(
    canvas: &mut Canvas,
    request: &Request,
    result: Result<RasterRefreshPlan, String>,
) -> Result<bool, String> {
    if canvas.editor.revision() != request.revision
        || canvas.editor.draft().is_some()
        || canvas.erase_gesture.is_some()
        || canvas.path_drag.is_some()
        || canvas.selection_drag.is_some()
        || canvas.marquee.is_some()
        || !canvas
            .editor
            .layers()
            .is_some_and(|layers| layers.same_storage(&request.source))
    {
        return Ok(false);
    }
    let changed = canvas
        .editor
        .commit_raster_refresh(result?)
        .map_err(|e| format!("{e:?}"))?;
    if changed {
        canvas.selected = None;
        canvas.sync_raster_source();
    }
    Ok(changed)
}
pub(super) unsafe fn poll(hwnd: HWND, state: &State) {
    let ready = state
        .rasterize_job
        .borrow()
        .as_ref()
        .is_some_and(Job::is_finished);
    if !ready {
        return;
    }
    let mut job = state.rasterize_job.borrow_mut().take().unwrap();
    let _ = KillTimer(Some(hwnd), TIMER);
    let result = job
        .worker
        .take()
        .unwrap()
        .join()
        .unwrap_or_else(|_| Err("Rasterization worker failed".into()));
    if job.cancel.load(Ordering::Acquire) {
        return;
    }
    let accepted = accept(&mut state.canvas.borrow_mut(), &job.request, result);
    match accepted {
        Ok(true) => {
            if let Err(error) = super::hit_region::update(hwnd, state) {
                *state.error.borrow_mut() = Some(error);
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        Ok(false) => {}
        Err(error) => report(hwnd, &error),
    }
}
unsafe fn report(hwnd: HWND, error: &str) {
    crate::desktop::modal_message::show(
        Some(hwnd),
        &HSTRING::from(crate::ui_text::format1(
            "action-rasterize-failed",
            "error",
            error,
        )),
        w!("Otter"),
        MB_OK | MB_ICONERROR,
    );
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "rasterize_input_schedule_tests.rs"]
mod schedule_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "rasterize_input_tests.rs"]
mod tests;

#[cfg(test)]
pub(super) unsafe fn append_menu(menu: HMENU, state: &State) -> windows::core::Result<()> {
    let busy = state.rasterize_job.borrow().is_some() || state.erase_job.borrow().is_busy();
    let (selected, all) = {
        let canvas = state.canvas.borrow();
        let display = state.resolved_display.borrow();
        let supported = !state.is_art();
        (
            supported
                && display.is_none()
                && canvas
                    .editor
                    .rasterizable_indices()
                    .any(|i| canvas.selected_indices_ref().binary_search(&i).is_ok()),
            supported
                && display.as_ref().map_or_else(
                    || canvas.editor.rasterizable_indices().next().is_some(),
                    |frame| {
                        frame
                            .editor
                            .as_deref()
                            .is_some_and(|editor| editor.rasterizable_indices().next().is_some())
                    },
                ),
        )
    };
    AppendMenuW(
        menu,
        MF_STRING
            | if selected && !busy {
                MF_ENABLED
            } else {
                MF_GRAYED
            },
        SELECTED,
        &HSTRING::from(crate::ui_text::text("action-rasterize-selection")),
    )?;
    AppendMenuW(
        menu,
        MF_STRING | if all && !busy { MF_ENABLED } else { MF_GRAYED },
        ALL,
        &HSTRING::from(crate::ui_text::text("action-rasterize-all")),
    )?;
    if state.rasterize_job.borrow().is_some() {
        AppendMenuW(
            menu,
            MF_STRING | MF_GRAYED,
            0,
            &HSTRING::from(crate::ui_text::text("action-rasterizing")),
        )?;
    }
    Ok(())
}
