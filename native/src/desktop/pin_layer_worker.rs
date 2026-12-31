//! Run one owned CPU operation while a native modal intent is active. Only paint and sent
//! messages are serviced; do not dispatch application commands recursively inside the transaction.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{WAIT_FAILED, WAIT_OBJECT_0};

pub(super) fn compose(
    stamp: DocumentStamp,
    stack: LayerStack,
    stop: &AtomicBool,
) -> Result<Prepared> {
    Prepared::compose(stamp, stack, crate::blur::cancel_check(stop)).map_err(failure)
}

#[inline(never)]
unsafe fn pump_modal_wait(d: &DocumentWindow, raw_thread: HANDLE, stop: &AtomicBool) {
    let handles = [raw_thread];
    let mut msg = MSG::default();
    loop {
        let event = MsgWaitForMultipleObjectsEx(
            Some(&handles),
            u32::MAX,
            QS_PAINT | QS_SENDMESSAGE,
            MWMO_INPUTAVAILABLE,
        );
        if event == WAIT_OBJECT_0 {
            break;
        }
        if event == WAIT_FAILED {
            stop.store(true, Ordering::Release);
            break;
        }
        if PeekMessageW(&mut msg, None, WM_PAINT, WM_PAINT, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                PostQuitMessage(msg.wParam.0 as i32);
                stop.store(true, Ordering::Release);
                break;
            }
            DispatchMessageW(&msg);
        }
        if !d.is_alive() || d.state.session_end.paused() {
            stop.store(true, Ordering::Release);
            break;
        }
    }
}

pub(super) unsafe fn run<T: Send + 'static>(
    d: &DocumentWindow,
    work: impl FnOnce(&AtomicBool) -> Result<T> + Send + 'static,
) -> Result<T> {
    let _guard = file_dialog::Guard::begin(&d.state.file_dialog).ok_or_else(stale)?;
    let permit = crate::edit_worker_budget::Permit::acquire_output()
        .ok_or_else(|| failure(LayerError::Budget))?;
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    let thread = otter_core::unwind::spawn_typed("otter-layer-composite", move || {
        let _permit = permit;
        work(&cancelled)
    })
    .map_err(|e| Error::new(E_FAIL, e.to_string()))?;
    if !thread.is_finished() {
        pump_modal_wait(d, HANDLE(thread.as_raw_handle()), &stop);
    }
    let joined = thread.join().map_err(|_| Error::from(E_FAIL))?;
    if stop.load(Ordering::Acquire) || !d.is_alive() || d.state.session_end.paused() {
        return Err(stale());
    }
    joined
}
