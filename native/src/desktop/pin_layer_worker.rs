//! Run one owned CPU operation while a native modal intent is active. Only paint and sent
//! messages are serviced; do not dispatch application commands recursively inside the transaction.
use super::*;
use crate::desktop::{
    open_image,
    paste_input::{self, Snapshot},
};
use std::sync::atomic::{AtomicBool, Ordering};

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

pub(super) unsafe fn import(
    d: &DocumentWindow,
    frozen: Frozen,
    paste: bool,
) -> Result<Option<Prepared>> {
    let hwnd = d.window.0;
    let snapshot = if paste {
        paste_input::read_image(hwnd, &d.state, false)?
    } else {
        let _guard = file_dialog::Guard::begin(&d.state.file_dialog).ok_or_else(stale)?;
        let Some(files) = open_image::choose(hwnd, false)? else {
            return Ok(None);
        };
        Snapshot::Files(files)
    };
    let label = tr("pin-layer-imported").to_owned();
    run(d, move |stop| {
        let _apt = crate::desktop::Apartment::new()?;
        let cancelled = crate::blur::cancel_check(stop);
        let image = match snapshot {
            Snapshot::Png(bytes)
                if otter_media::anim_container_sniff::sniff_animated(&bytes).is_none() =>
            {
                Image::from_encoded_with_cancel(&bytes, &cancelled)?
            }
            Snapshot::Dib(bytes) => {
                crate::desktop::clipboard_dib::decode_with_cancel(&bytes, cancelled)?
            }
            Snapshot::Files(paths) if paths.len() == 1 => {
                Image::open_with_cancel(&paths[0], &cancelled)?
            }
            _ => return Err(Error::from(E_INVALIDARG)),
        };
        let size = (image.width, image.height);
        let (w, h) = frozen.stack.size;
        let mut plane = Plane {
            size,
            offset: (0, 0),
            pixels: image.pixels,
        };
        if size.0 > w || size.1 > h {
            let percent = (w * 100 / size.0).min(h * 100 / size.1);
            plane = plane.transformed(false, percent).map_err(failure)?;
        }
        plane.offset = (
            ((w - plane.size.0) / 2) as i32,
            ((h - plane.size.1) / 2) as i32,
        );
        let stack = frozen.stack.adding(label, plane).map_err(failure)?;
        compose(frozen.stamp, stack, stop).map(Some)
    })
}
