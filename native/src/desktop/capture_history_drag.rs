//! CaptureHistory direct card drag-out lifecycle, timer polling, and batch input assembly.
use super::State;
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::Win32::Foundation::{HWND, WPARAM};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, IsWindow, KillTimer, SetTimer, GWLP_USERDATA, MSG,
};

pub(super) const DRAG_TIMER: usize = 0x4F71;

#[derive(Default)]
pub(super) struct DragState {
    job: RefCell<Option<crate::desktop::drag_batch_prepare::Job>>,
    active: RefCell<Option<Arc<AtomicBool>>>,
    copy_sequence: Cell<Option<u32>>,
    copy_generation: Cell<usize>,
    copy_only: Cell<bool>,
}

impl DragState {
    pub(super) fn is_busy(&self) -> bool {
        self.job.borrow().is_some() || self.active.borrow().is_some()
    }

    pub(super) fn retire(&self) -> Option<crate::desktop::drag_batch_prepare::Job> {
        self.cancel_copy();
        let job = self.job.borrow_mut().take()?;
        job.cancel();
        Some(job)
    }

    fn replace_copy(&self, sequence: Option<u32>) {
        self.copy_generation
            .set(self.copy_generation.get().wrapping_add(1));
        self.copy_sequence.set(sequence);
    }

    fn cancel_copy(&self) {
        // Closing history can hide a still-valid HWND. Revoke separately from
        // the consumed sequence so EmptyClipboard reentrancy cannot publish.
        self.replace_copy(None);
        if let Some(signal) = self.active.borrow().as_ref() {
            signal.store(true, Ordering::Release);
        }
    }

    fn take_copy(&self) -> Option<(u32, usize)> {
        self.copy_sequence
            .take()
            .map(|sequence| (sequence, self.copy_generation.get()))
    }

    fn copy_current(&self, generation: usize) -> bool {
        self.copy_generation.get() == generation
    }

    fn request_copy(&self, sequence: u32) -> bool {
        let Some(signal) = self.active.borrow().clone() else {
            return false;
        };
        // Ctrl+C inside OLE is fresh authorization, not the earlier drag's
        // clipboard snapshot. Preserve later copies while OLE unwinds.
        self.replace_copy(Some(sequence));
        signal.store(true, Ordering::Release);
        true
    }

    #[cfg(test)]
    pub(super) fn install_gated(&self, gate: std::sync::mpsc::Receiver<()>) -> Arc<AtomicBool> {
        let (job, cancel) = crate::desktop::drag_batch_prepare::Job::gated(gate);
        assert!(self.job.borrow_mut().replace(job).is_none());
        cancel
    }
}

pub(super) fn collect_inputs(
    state: &State,
    rank: Option<usize>,
    root: PathBuf,
) -> Vec<crate::desktop::drag_prepare::Input> {
    let data = state.data.borrow();
    let mut keys = state.grid.borrow().selected.clone();
    if let Some(rank) = rank {
        let Some(clicked) = state
            .filter
            .borrow()
            .shots
            .get(rank)
            .and_then(|&i| data.screenshots.get(i))
        else {
            return Vec::new();
        };
        if keys.len() < 2 || !keys.iter().any(|key| Arc::ptr_eq(key, &clicked.key)) {
            keys = vec![clicked.key.clone()];
        }
    }
    let view = state.view.borrow();
    let inputs: Vec<_> = keys
        .iter()
        .take(crate::desktop::open_job::MAX_BATCH)
        .enumerate()
        .filter_map(|(i, key)| {
            let shot = data.by_key(key)?;
            let preview = view.previews.get(shot)?;
            let stem = format!("history_{}_{}x{}", i + 1, shot.width, shot.height);
            Some(crate::desktop::drag_prepare::Input::from_history_original(
                preview.image.clone(),
                view.profile_root.clone(),
                shot.original_digest.clone(),
                shot.pending_original.clone(),
                root.clone(),
                stem,
                Default::default(),
            ))
        })
        .collect();
    // Never silently deliver a subset when one selected preview is unavailable.
    if inputs.len() == keys.len() {
        inputs
    } else {
        Vec::new()
    }
}

pub(super) unsafe fn start_for_card(hwnd: HWND, state: &State, rank: usize) {
    start(hwnd, state, Some(rank), None);
}

pub(super) unsafe fn copy_selection(hwnd: HWND, state: &State) {
    start(hwnd, state, None, Some(GetClipboardSequenceNumber()));
}

unsafe fn start(hwnd: HWND, state: &State, rank: Option<usize>, sequence: Option<u32>) {
    if state.drag.is_busy() {
        return;
    }
    let Ok(root) = crate::desktop::drag_input::profile() else {
        return;
    };
    let inputs = collect_inputs(state, rank, root);
    if inputs.is_empty() || SetTimer(Some(hwnd), DRAG_TIMER, 50, None) == 0 {
        return;
    }
    match crate::desktop::drag_batch_prepare::Job::start(inputs) {
        Ok(job) => {
            state.drag.copy_only.set(rank.is_none());
            state.drag.replace_copy(sequence);
            *state.drag.job.borrow_mut() = Some(job);
        }
        Err(error) => {
            let _ = KillTimer(Some(hwnd), DRAG_TIMER);
            eprintln!("native-history-drag: {error}");
        }
    }
}

pub(super) unsafe fn cancel(hwnd: HWND, state: &State) {
    state.drag.cancel_copy();
    let finished = state.drag.job.borrow().as_ref().is_none_or(|job| {
        job.cancel();
        job.is_finished()
    });
    if finished {
        let job = state.drag.job.borrow_mut().take();
        let _ = KillTimer(Some(hwnd), DRAG_TIMER);
        drop(job);
    }
}

pub(super) unsafe fn on_key(state: &State, wp: WPARAM) -> bool {
    if wp.0 == b'C' as usize && GetKeyState(VK_CONTROL.0 as i32) < 0 {
        return state.drag.request_copy(GetClipboardSequenceNumber());
    }
    if wp.0 == VK_ESCAPE.0 as usize && state.drag.active.borrow().is_some() {
        state.drag.cancel_copy();
        return true;
    }
    false
}

unsafe fn copy_key(hwnd: HWND, message: &MSG) -> bool {
    if !IsWindow(Some(hwnd)).as_bool()
        || crate::desktop::clipboard_input::is_edit_control(message.hwnd)
    {
        return false;
    }
    (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State)
        .as_ref()
        .is_some_and(|state| on_key(state, message.wParam))
}

pub(super) unsafe fn poll(hwnd: HWND, state: &State) {
    let held = GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0;
    if (!held && !state.drag.copy_only.get())
        || state
            .drag
            .job
            .borrow()
            .as_ref()
            .is_some_and(|job| job.is_cancelled())
    {
        cancel(hwnd, state);
        return;
    }
    if !state
        .drag
        .job
        .borrow()
        .as_ref()
        .is_some_and(|job| job.is_finished())
    {
        return;
    }
    // Release every RefCell borrow before entering the reentrant OLE DoDragDrop loop.
    let mut job = state.drag.job.borrow_mut().take().unwrap();
    let _ = KillTimer(Some(hwnd), DRAG_TIMER);
    let Some(Ok(Some(ready))) = job.take_ready() else {
        return;
    };
    if state.drag.copy_only.replace(false) {
        let Some((sequence, generation)) = state.drag.take_copy() else {
            return;
        };
        if sequence == 0 || GetClipboardSequenceNumber() != sequence {
            return;
        }
        let result = ready.commit_with_handles(&AtomicBool::new(false)).and_then(
            |(paths, _preview, _lock, _handles)| {
                crate::desktop::clipboard::copy_files_checked(hwnd, &paths, sequence, || {
                    state.drag.copy_current(generation) && IsWindow(Some(hwnd)).as_bool()
                })
                .map_err(|error| error.to_string())
            },
        );
        if let Err(error) = result {
            eprintln!("native-history-copy: {error}");
        }
        return;
    }
    let signal = Arc::new(AtomicBool::new(false));
    *state.drag.active.borrow_mut() = Some(signal.clone());
    let _copy_hook = crate::desktop::drag_input::CopyHook::begin(hwnd, copy_key);
    let result = crate::desktop::drag_batch_prepare::run_ole_export(ready, signal, |paths| {
        if let Some((sequence, generation)) = state.drag.take_copy() {
            crate::desktop::clipboard::copy_files_checked(hwnd, paths, sequence, || {
                state.drag.copy_current(generation) && IsWindow(Some(hwnd)).as_bool()
            })
            .map_err(|error| error.to_string())?;
        }
        Ok(())
    });
    state.drag.active.borrow_mut().take();
    if let Err(error) = result {
        eprintln!("native-history-drag: {error}");
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
mod tests {
    use super::*;

    #[test]
    fn history_drag_copy_captures_fresh_authorization_and_retirement_revokes_it() {
        let drag = DragState::default();
        assert!(!drag.request_copy(40));
        assert_eq!(drag.copy_sequence.get(), None);
        let cancel = Arc::new(AtomicBool::new(false));
        *drag.active.borrow_mut() = Some(cancel.clone());
        for sequence in [41, 42] {
            cancel.store(false, Ordering::Release);
            assert!(drag.request_copy(sequence));
            assert_eq!(drag.copy_sequence.get(), Some(sequence));
            assert!(cancel.load(Ordering::Acquire));
        }
        assert!(drag.retire().is_none());
        assert_eq!(drag.copy_sequence.get(), None);
    }

    #[test]
    fn history_copy_close_during_clipboard_clear_revokes_consumed_authorization() {
        for action in ["none", "close", "retire", "new request"] {
            let drag = DragState::default();
            drag.replace_copy(Some(41));
            let (sequence, generation) = drag.take_copy().unwrap();
            assert_eq!(sequence, 41);
            assert_eq!(drag.copy_sequence.get(), None);
            let transferred = Cell::new(false);
            let result = crate::desktop::clipboard::transfer_guarded(
                || drag.copy_current(generation),
                || drag.copy_current(generation),
                || {
                    match action {
                        "close" => drag.cancel_copy(),
                        "retire" => assert!(drag.retire().is_none()),
                        "new request" => drag.replace_copy(Some(42)),
                        _ => {}
                    }
                    Ok(())
                },
                || {
                    transferred.set(true);
                    Ok(())
                },
            );
            assert_eq!(result.is_ok(), action == "none", "{action}");
            assert_eq!(transferred.get(), action == "none", "{action}");
            if action == "new request" {
                assert_eq!(drag.take_copy().unwrap().0, 42);
            }
        }
    }
}
