//! After staging completes, revalidate provenance and enter OLE; published cache files survive drag cancellation/window closure.
use super::*;
use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
use windows::Win32::System::Threading::GetCurrentThreadId;

type CopyTarget = (HWND, unsafe fn(HWND, &MSG) -> bool);
thread_local! {
    static OLE_TARGET: Cell<Option<CopyTarget>> = const { Cell::new(None) };
}

pub(in crate::desktop) struct CopyHook(HHOOK);
impl CopyHook {
    pub(in crate::desktop) unsafe fn begin(
        hwnd: HWND,
        accept: unsafe fn(HWND, &MSG) -> bool,
    ) -> Option<Self> {
        if OLE_TARGET.get().is_some() {
            return None;
        }
        let hook =
            SetWindowsHookExW(WH_GETMESSAGE, Some(ole_filter), None, GetCurrentThreadId()).ok()?;
        OLE_TARGET.set(Some((hwnd, accept)));
        Some(Self(hook))
    }
}
impl Drop for CopyHook {
    fn drop(&mut self) {
        unsafe {
            let _ = UnhookWindowsHookEx(self.0);
        }
        OLE_TARGET.set(None);
    }
}

unsafe extern "system" fn ole_filter(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wp.0 == PM_REMOVE.0 as usize && lp.0 != 0 {
        let message = &mut *(lp.0 as *mut MSG);
        if message.message == WM_KEYDOWN
            && message.wParam.0 == 0x43
            && GetKeyState(VK_CONTROL.0 as i32) < 0
            && GetKeyState(VK_MENU.0 as i32) >= 0
        {
            if let Some((hwnd, accept)) = OLE_TARGET.get() {
                if accept(hwnd, message) {
                    message.message = WM_NULL;
                    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

unsafe fn pin_copy_key(hwnd: HWND, message: &MSG) -> bool {
    if !crate::desktop::host_lifetime::owns(hwnd) {
        return false;
    }
    let state = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State);
    if state.click.active()
        || !state.inline_text.try_borrow().is_ok_and(|t| t.is_none())
        || crate::desktop::clipboard_input::is_edit_control(message.hwnd)
    {
        return false;
    }
    let Some(signal) = state
        .drag
        .active
        .try_borrow()
        .ok()
        .and_then(|active| active.clone())
    else {
        return false;
    };
    if message.lParam.0 & (1 << 30) == 0 {
        state.drag.copy_requested.set(true);
    }
    signal.store(true, Ordering::Release);
    true
}

pub(super) unsafe fn poll(hwnd: HWND, state: &State, held: bool) {
    if state.drag.pending_batch.borrow().is_some() {
        poll_batch(hwnd, state, held);
        return;
    }
    poll_preview(hwnd, state, held, |path, cancel, preview| {
        // File publication/handle preparation may cross key release; do not start a new OLE gesture after the user already released the key.
        if GetAsyncKeyState(VK_LBUTTON.0 as i32) >= 0 {
            return Ok(());
        }
        let source =
            crate::desktop::file_drop::OleSource::begin(state.unit_id.clone(), path.clone());
        source.capture(state);
        crate::desktop::drag_transport::drag_export_snapshot(path, cancel, &preview)
            .map(|outcome| {
                if outcome != crate::desktop::drag_transport::Outcome::Cancelled {
                    source.delivered()
                }
            })
            .map_err(|error| error.to_string())
    });
}
struct Active<'a>(&'a Session);
impl Drop for Active<'_> {
    fn drop(&mut self) {
        if let Some(signal) = self.0.active.borrow_mut().take() {
            signal.store(true, Ordering::Release);
        }
    }
}
#[cfg(test)]
pub(super) unsafe fn poll_using(
    hwnd: HWND,
    state: &State,
    held: bool,
    publish: impl FnOnce(PathBuf, Arc<AtomicBool>) -> Result<(), String>,
) {
    poll_preview(hwnd, state, held, |path, cancel, _| publish(path, cancel));
}
unsafe fn poll_preview(
    hwnd: HWND,
    state: &State,
    held: bool,
    publish: impl FnOnce(
        PathBuf,
        Arc<AtomicBool>,
        crate::desktop::drag_preview::Preview,
    ) -> Result<(), String>,
) {
    if !IsWindow(Some(hwnd)).as_bool() {
        dispose(hwnd, state);
        return;
    }
    if !held
        || state
            .drag
            .pending
            .borrow()
            .as_ref()
            .is_some_and(|pending| pending.job.is_cancelled())
    {
        cancel(hwnd, state);
        return;
    }
    if !state
        .drag
        .pending
        .borrow()
        .as_ref()
        .is_some_and(|pending| pending.job.is_finished())
    {
        return;
    }
    let mut pending = state.drag.pending.borrow_mut().take().unwrap();
    let _ = KillTimer(Some(hwnd), TIMER);
    state.drag.origin.set(None);
    state.drag.copy_requested.set(false);
    // Releasing preparation-phase mouse capture may reenter the window procedure; the task has left its slot and cannot be reclaimed twice.
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if !IsWindow(Some(hwnd)).as_bool()
        || state.modals.blocked()
        || (pending.original && crate::desktop::pin_anim_extract::untouched(state).is_none())
        || state.file_dialog.get()
        || state.group_locked.get()
        || state.inline_text.borrow().is_some()
        || !pending.stamp.matches(
            &state.canvas.borrow(),
            state.resolved_display.borrow().as_ref(),
        )
    {
        return;
    }
    let result = (|| -> Result<(), String> {
        let Some(staged) = pending
            .job
            .take_ready()
            .ok_or("Missing completed drag task")??
        else {
            return Ok(());
        };
        let signal = Arc::new(AtomicBool::new(false));
        let (path, preview, _cache_lock) =
            staged.publish(&signal).map_err(|error| error.to_string())?;
        // The cache lock blocks application cleanup; read-only handles prevent rewriting but allow Shell to move the exclusive export copy with Shift.
        let _file = OpenOptions::new()
            .read(true)
            .share_mode(
                windows::Win32::Storage::FileSystem::FILE_SHARE_READ.0
                    | windows::Win32::Storage::FileSystem::FILE_SHARE_DELETE.0,
            )
            .open(&path)
            .map_err(|error| error.to_string())?;
        let _modal = crate::desktop::file_dialog::Guard::begin(&state.file_dialog)
            .ok_or("Drag modal already active")?;
        *state.drag.active.borrow_mut() = Some(signal.clone());
        let _active = Active(&state.drag);
        let _copy_hook = CopyHook::begin(hwnd, pin_copy_key);
        publish(path, signal, preview)
    })();
    if let Err(error) = result {
        eprintln!("native-drag: {error}");
    }
    if state.drag.copy_requested.replace(false) && IsWindow(Some(hwnd)).as_bool() {
        crate::desktop::copy_job::start(hwnd, state);
    }
}

unsafe fn poll_batch(hwnd: HWND, state: &State, held: bool) {
    if !IsWindow(Some(hwnd)).as_bool() {
        dispose(hwnd, state);
        return;
    }
    if !held
        || state
            .drag
            .pending_batch
            .borrow()
            .as_ref()
            .is_some_and(|pending| pending.job.is_cancelled())
    {
        cancel(hwnd, state);
        return;
    }
    if !state
        .drag
        .pending_batch
        .borrow()
        .as_ref()
        .is_some_and(|pending| pending.job.is_finished())
    {
        return;
    }
    let mut pending = state.drag.pending_batch.borrow_mut().take().unwrap();
    let _ = KillTimer(Some(hwnd), TIMER);
    state.drag.origin.set(None);
    state.drag.copy_requested.set(false);
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    let valid = IsWindow(Some(hwnd)).as_bool()
        && !state.modals.blocked()
        && !state.file_dialog.get()
        && !state.group_locked.get()
        && state.inline_text.borrow().is_none()
        && pending.stamps.iter().all(|(target_hwnd, marker, stamp)| {
            IsWindow(Some(*target_hwnd)).as_bool()
                && GetWindowLongPtrW(*target_hwnd, GWLP_USERDATA) == *marker
                && crate::desktop::host_lifetime::owns(*target_hwnd)
                && {
                    let target = &*(*marker as *const State);
                    !target.file_dialog.get()
                        && !target.group_locked.get()
                        && crate::desktop::display_snapshot::ready(target)
                        && target.canvas.try_borrow().is_ok_and(|c| {
                            target
                                .resolved_display
                                .try_borrow()
                                .is_ok_and(|f| stamp.matches(&c, f.as_ref()))
                        })
                }
        });
    if !valid {
        return;
    }
    let result = (|| -> Result<(), String> {
        let Some(ready) = pending
            .job
            .take_ready()
            .ok_or("Missing completed batch drag task")??
        else {
            return Ok(());
        };
        let signal = Arc::new(AtomicBool::new(false));
        let _modal = crate::desktop::file_dialog::Guard::begin(&state.file_dialog)
            .ok_or("Drag modal already active")?;
        *state.drag.active.borrow_mut() = Some(signal.clone());
        let _active = Active(&state.drag);
        let _copy_hook = CopyHook::begin(hwnd, pin_copy_key);
        crate::desktop::drag_batch_prepare::run_ole_export(ready, signal, |paths| {
            if state.drag.copy_requested.replace(false) && IsWindow(Some(hwnd)).as_bool() {
                crate::desktop::clipboard::copy_files(hwnd, paths)
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        })
    })();
    if let Err(error) = result {
        eprintln!("native-drag-batch: {error}");
    }
}
