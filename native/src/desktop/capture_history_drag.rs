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
use windows::Win32::{
    Foundation::*,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub(super) const DRAG_TIMER: usize = 0x4F71;

#[derive(Default)]
pub(super) struct DragState {
    job: RefCell<Option<crate::desktop::drag_batch_prepare::Job>>,
    active: RefCell<Option<Arc<AtomicBool>>>,
    copy_requested: Cell<bool>,
    copy_only: Cell<bool>,
}

impl DragState {
    pub(super) fn is_busy(&self) -> bool {
        self.job.borrow().is_some() || self.active.borrow().is_some()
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
    start(hwnd, state, Some(rank));
}

pub(super) unsafe fn copy_selection(hwnd: HWND, state: &State) {
    start(hwnd, state, None);
}

unsafe fn start(hwnd: HWND, state: &State, rank: Option<usize>) {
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
            *state.drag.job.borrow_mut() = Some(job);
        }
        Err(error) => {
            let _ = KillTimer(Some(hwnd), DRAG_TIMER);
            eprintln!("native-history-drag: {error}");
        }
    }
}

pub(super) unsafe fn cancel(hwnd: HWND, state: &State) {
    state.drag.copy_requested.set(false);
    if let Some(signal) = state.drag.active.borrow().as_ref() {
        signal.store(true, Ordering::Release);
    }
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
    let Some(signal) = state.drag.active.borrow().clone() else {
        return false;
    };
    if wp.0 == b'C' as usize && GetKeyState(VK_CONTROL.0 as i32) < 0 {
        state.drag.copy_requested.set(true);
        signal.store(true, Ordering::Release);
        return true;
    }
    if wp.0 == VK_ESCAPE.0 as usize {
        signal.store(true, Ordering::Release);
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
    state.drag.copy_requested.set(false);
    let Some(Ok(Some(ready))) = job.take_ready() else {
        return;
    };
    if state.drag.copy_only.replace(false) {
        let result = ready.commit_with_handles(&AtomicBool::new(false)).and_then(
            |(paths, _preview, _lock, _handles)| {
                crate::desktop::clipboard::copy_files(hwnd, &paths)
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
        if state.drag.copy_requested.replace(false) && IsWindow(Some(hwnd)).as_bool() {
            crate::desktop::clipboard::copy_files(hwnd, paths)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    });
    state.drag.active.borrow_mut().take();
    if let Err(error) = result {
        eprintln!("native-history-drag: {error}");
    }
}
