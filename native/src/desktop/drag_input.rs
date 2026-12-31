//! Shift drag-out gestures and single-slot preparation tasks; completion timers run only during active preparation, with no UI borrows across OLE.
use super::{drag_prepare, State};
use crate::win_prelude::windowsandmessaging::*;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[path = "drag_input_finish.rs"]
mod finish;
pub(super) use finish::CopyHook;
const TIMER: usize = 0x4F62;
#[derive(Default)]
pub(super) struct Session {
    origin: Cell<Option<(i32, i32)>>,
    link: Cell<bool>,
    crossed: Cell<bool>,
    pending: RefCell<Option<Pending>>,
    pending_batch: RefCell<Option<PendingBatch>>,
    active: RefCell<Option<Arc<AtomicBool>>>,
    copy_requested: Cell<bool>,
}
struct Pending {
    job: drag_prepare::Job,
    stamp: super::display_snapshot::Stamp,
    original: bool,
}
struct PendingBatch {
    job: super::drag_batch_prepare::Job,
    stamps: Vec<(HWND, isize, super::display_snapshot::Stamp)>,
}
impl Session {
    pub(super) fn is_busy(&self) -> bool {
        // A cancelled preparation still owns its worker until the timer reaps it.
        self.origin.get().is_some()
            || self.pending.borrow().is_some()
            || self.pending_batch.borrow().is_some()
            || self.active.borrow().is_some()
    }

    pub(super) fn retire_preparation(&self) -> Option<drag_prepare::Job> {
        let pending = self.pending.borrow_mut().take()?;
        pending.job.cancel();
        Some(pending.job)
    }

    pub(super) fn retire_batch_preparation(&self) -> Option<super::drag_batch_prepare::Job> {
        let pending = self.pending_batch.borrow_mut().take()?;
        pending.job.cancel();
        Some(pending.job)
    }
}

#[cfg(test)]
pub(super) fn install_gated(
    state: &State,
    release: std::sync::mpsc::Receiver<()>,
    returned: std::sync::mpsc::Sender<bool>,
) {
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let worker = otter_core::unwind::spawn_typed_unnamed(move || {
        let _ = release.recv_timeout(std::time::Duration::from_secs(5));
        returned
            .send(worker_cancel.load(Ordering::Acquire))
            .unwrap();
        Ok(None)
    });
    *state.drag.pending.borrow_mut() = Some(Pending {
        original: false,
        job: drag_prepare::Job::from_test_worker(worker, cancel),
        stamp: super::display_snapshot::Stamp::capture(&state.canvas.borrow(), None),
    });
}

fn can_begin(state: &State) -> bool {
    // Editing tools own Shift for additive selection/shape constraints; drag-out takes gestures only in pan/browse mode.
    let canvas = state.canvas.borrow();
    (canvas.tool == crate::editor::Tool::Pan
        || (canvas.tool == crate::editor::Tool::Select
            && !canvas.selection_enabled
            && canvas.pin_move_ready()))
        && (canvas.image.is_some() || state.resolved_display.borrow().is_some())
}
unsafe fn can_begin_with_modifiers(state: &State) -> bool {
    can_begin(state)
        || (GetKeyState(VK_MENU.0 as i32) < 0 && {
            let canvas = state.canvas.borrow();
            canvas.pin_move_ready()
                && (canvas.image.is_some() || state.resolved_display.borrow().is_some())
        })
}
fn point(lp: LPARAM) -> (i32, i32) {
    (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32)
}
fn crossed(start: (i32, i32), current: (i32, i32), threshold: (i32, i32)) -> bool {
    start.0.abs_diff(current.0) >= threshold.0.max(1) as u32
        || start.1.abs_diff(current.1) >= threshold.1.max(1) as u32
}
pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    let active = state.drag.active.borrow().clone();
    if let Some(cancel) = active {
        if msg == WM_KEYDOWN
            && wp.0 == 0x43
            && GetKeyState(VK_CONTROL.0 as i32) < 0
            && GetKeyState(VK_MENU.0 as i32) >= 0
        {
            if lp.0 & (1 << 30) == 0 {
                state.drag.copy_requested.set(true);
            }
            cancel.store(true, Ordering::Release);
            return Some(LRESULT(0));
        }
        if matches!(msg, WM_CLOSE | WM_DESTROY | WM_CANCELMODE)
            || (msg == WM_KEYDOWN && wp.0 == VK_ESCAPE.0 as usize)
        {
            cancel.store(true, Ordering::Release);
        }
        // OLE owns the gesture; nested messages must not start editing or a second export/file dialog.
        if matches!(
            msg,
            WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_LBUTTONDBLCLK
                | WM_MOUSEMOVE
                | WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL
                | WM_KEYDOWN
                | WM_KEYUP
                | WM_COMMAND
                | WM_CONTEXTMENU
        ) {
            return Some(LRESULT(0));
        }
        return None;
    }
    let engaged = state.drag.origin.get().is_some()
        || state
            .drag
            .pending
            .borrow()
            .as_ref()
            .is_some_and(|pending| !pending.job.is_cancelled())
        || state
            .drag
            .pending_batch
            .borrow()
            .as_ref()
            .is_some_and(|pending| !pending.job.is_cancelled());
    match msg {
        WM_TIMER if wp.0 == TIMER => {
            finish::poll(hwnd, state, GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0);
        }
        WM_DESTROY => {
            dispose(hwnd, state);
            return None;
        }
        WM_CLOSE | WM_CANCELMODE | WM_KILLFOCUS | WM_CAPTURECHANGED => {
            cancel(hwnd, state);
            return None;
        }
        WM_KEYDOWN if engaged && wp.0 == VK_ESCAPE.0 as usize => cancel(hwnd, state),
        WM_LBUTTONUP if engaged && state.drag.link.get() => {
            let (x, y) = point(lp);
            let mut pt = POINT { x, y };
            let valid = GetCapture() == hwnd
                && (state.drag.crossed.get()
                    || state.drag.origin.get().is_some_and(|origin| {
                        crossed(
                            origin,
                            (x, y),
                            (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)),
                        )
                    }))
                && windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut pt).as_bool();
            cancel(hwnd, state);
            if valid && state.lifetime.owns(hwnd) {
                super::pin_layer_tree_actions::enqueue(
                    hwnd,
                    state,
                    super::pin_layer_tree_actions::DeferredLayerCommand::Link(pt),
                );
            }
        }
        WM_LBUTTONUP if engaged => cancel(hwnd, state),
        WM_SETCURSOR if engaged && state.drag.link.get() => {
            if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                let _ = SetCursor(Some(cursor));
            }
            return Some(LRESULT(1));
        }
        WM_NCHITTEST
            if state.canvas.borrow().pinned
                && GetKeyState(VK_SHIFT.0 as i32) < 0
                && can_begin_with_modifiers(state) =>
        {
            return Some(LRESULT(HTCLIENT as isize))
        }
        WM_LBUTTONDOWN if GetKeyState(VK_SHIFT.0 as i32) < 0 && can_begin_with_modifiers(state) => {
            if state.modals.blocked()
                || state.file_dialog.get()
                || super::group_lock::editing_busy(state)
                || !super::display_snapshot::ready(state)
            {
                return Some(LRESULT(0));
            }
            if engaged
                || state.drag.pending.borrow().is_some()
                || state.drag.pending_batch.borrow().is_some()
            {
                return Some(LRESULT(0));
            }
            state.drag.origin.set(Some(point(lp)));
            state.drag.link.set(GetKeyState(VK_MENU.0 as i32) < 0);
            state.drag.crossed.set(false);
            SetCapture(hwnd);
        }
        WM_MOUSEMOVE if engaged => {
            if GetKeyState(VK_LBUTTON.0 as i32) >= 0 {
                cancel(hwnd, state);
            } else if let Some(origin) = state.drag.origin.get() {
                if state.drag.pending.borrow().is_none()
                    && state.drag.pending_batch.borrow().is_none()
                    && (state.drag.crossed.get()
                        || crossed(
                            origin,
                            point(lp),
                            (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)),
                        ))
                {
                    if state.drag.link.get() {
                        state.drag.crossed.set(true);
                        let (x, y) = point(lp);
                        let mut pt = POINT { x, y };
                        if windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut pt).as_bool() {
                            super::application::pin_layer_actions::preview::request(hwnd, pt, None);
                        }
                    } else if let Err(error) = start(hwnd, state, profile()) {
                        cancel(hwnd, state);
                        eprintln!("native-drag: {error}");
                    }
                }
            }
        }
        _ => return None,
    }
    Some(LRESULT(0))
}
pub(super) fn profile() -> Result<PathBuf, String> {
    let root = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
    let local = std::env::var_os("LOCALAPPDATA");
    crate::settings_profile::select(None, root.as_deref(), local.as_deref(), false)
        .map_err(str::to_owned)?
        .and_then(|selection| selection.path.parent().map(|path| path.to_owned()))
        .ok_or_else(|| "Missing native drag profile".into())
}
unsafe fn start(hwnd: HWND, state: &State, root: Result<PathBuf, String>) -> Result<(), String> {
    // Cancelled tasks still encoding occupy the sole slot; prohibit owner replacement or accumulating background tasks.
    if state.drag.pending.borrow().is_some() || state.drag.pending_batch.borrow().is_some() {
        return Err("Native drag preparation is still active".into());
    }
    if !super::display_snapshot::ready(state) {
        return Err(crate::ui_text::text("display-output-edit-pending").into());
    }
    let root = root?;
    let selected = super::application::chrome::selected_hosts(&state.chrome, hwnd)?;
    if selected.len() >= 2 {
        if selected.len() > super::open_job::MAX_BATCH {
            return Err("Too many selected pins for native batch drag".into());
        }
        let mut inputs = Vec::with_capacity(selected.len());
        let mut stamps = Vec::with_capacity(selected.len());
        // Freeze the complete ordered selection before starting any worker or timer.
        // Unsupported or busy members reject the group; never fall back to one pin.
        for (target_hwnd, marker) in selected {
            let target = &*(marker as *const State);
            let canvas = target
                .canvas
                .try_borrow()
                .map_err(|_| "Selected drag pin is being edited")?;
            let frame = target
                .resolved_display
                .try_borrow()
                .map_err(|_| "Selected drag display is being updated")?;
            if !canvas.pinned
                || canvas.minified.is_some()
                || target.live_pin.get()
                || target.anim_active.get()
                || target.is_art()
                || target.group_locked.get()
                || target.file_dialog.get()
                || target.modals.blocked()
                || super::group_lock::editing_busy(target)
                || (target_hwnd != hwnd && target.drag.is_busy())
                || !super::display_snapshot::ready(target)
            {
                return Err("Selected pin is not ready for native batch drag".into());
            }
            let name = super::export_naming::suggested_drag(target)
                .ok_or("Cannot render selected drag filename")?;
            let stem = name
                .strip_suffix(".png")
                .ok_or("Invalid selected drag filename")?
                .to_owned();
            let input = drag_prepare::Input::capture(
                &canvas,
                frame.as_ref(),
                root.clone(),
                stem,
                target.cache_policy.get(),
            )
            .ok_or("Missing selected drag image")?;
            stamps.push((
                target_hwnd,
                marker,
                super::display_snapshot::Stamp::capture(&canvas, frame.as_ref()),
            ));
            inputs.push(input);
        }
        if SetTimer(Some(hwnd), TIMER, 50, None) == 0 {
            return Err("Cannot schedule native drag preparation".into());
        }
        return match super::drag_batch_prepare::Job::start(inputs) {
            Ok(job) => {
                *state.drag.pending_batch.borrow_mut() = Some(PendingBatch { job, stamps });
                Ok(())
            }
            Err(error) => {
                let _ = KillTimer(Some(hwnd), TIMER);
                Err(error)
            }
        };
    }
    let name = super::export_naming::suggested_drag(state).ok_or("Cannot render drag filename")?;
    let stem = name
        .strip_suffix(".png")
        .ok_or("Invalid drag filename")?
        .to_owned();
    let original = super::pin_anim_extract::untouched(state);
    let original_output = original.is_some();
    let canvas = state.canvas.borrow();
    let frame = state.resolved_display.borrow();
    let input = drag_prepare::Input::capture(
        &canvas,
        frame.as_ref(),
        root,
        stem,
        state.cache_policy.get(),
    )
    .ok_or("Missing drag image")?
    .with_animation(original);
    let stamp = super::display_snapshot::Stamp::capture(&canvas, frame.as_ref());
    drop(frame);
    drop(canvas);
    if SetTimer(Some(hwnd), TIMER, 50, None) == 0 {
        return Err("Cannot schedule native drag preparation".into());
    }
    match drag_prepare::Job::start(input) {
        Ok(job) => {
            *state.drag.pending.borrow_mut() = Some(Pending {
                job,
                stamp,
                original: original_output,
            })
        }
        Err(error) => {
            let _ = KillTimer(Some(hwnd), TIMER);
            return Err(error);
        }
    }
    Ok(())
}
unsafe fn cancel(hwnd: HWND, state: &State) {
    if state.drag.link.replace(false) {
        super::application::pin_layer_actions::preview::cancel(hwnd);
    }
    state.drag.crossed.set(false);
    state.drag.copy_requested.set(false);
    let owned_capture = state.drag.origin.take().is_some();
    let finished = {
        let pending = state.drag.pending.borrow();
        let batch = state.drag.pending_batch.borrow();
        let single_done = pending.as_ref().is_none_or(|pending| {
            pending.job.cancel();
            pending.job.is_finished()
        });
        let batch_done = batch.as_ref().is_none_or(|pending| {
            pending.job.cancel();
            pending.job.is_finished()
        });
        single_done && batch_done
    };
    if finished {
        let pending = state.drag.pending.borrow_mut().take();
        let batch = state.drag.pending_batch.borrow_mut().take();
        let _ = KillTimer(Some(hwnd), TIMER);
        drop((pending, batch));
    }
    // Ordinary cancellation does not join threads inside WIC encoding; the existing active timer reclaims them after completion.
    // If later edits acquired capture, reclaiming old tasks must not release the new gesture's mouse capture.
    if owned_capture && GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
}
unsafe fn dispose(hwnd: HWND, state: &State) {
    cancel(hwnd, state);
    let _ = KillTimer(Some(hwnd), TIMER);
    // If the thread has not exited, State temporarily retains the task until the application moves it out; never join in WM_DESTROY.
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "drag_input_tests.rs"]
mod tests;
