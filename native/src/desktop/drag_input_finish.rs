//! After staging completes, revalidate provenance and enter OLE; published cache files survive drag cancellation/window closure.
use super::*;
use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
use windows::Win32::System::Threading::GetCurrentThreadId;

thread_local! {
    static OLE_TARGET: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
}

struct CopyHook(HHOOK);
impl CopyHook {
    unsafe fn begin(hwnd: HWND) -> Option<Self> {
        let hook =
            SetWindowsHookExW(WH_GETMESSAGE, Some(ole_filter), None, GetCurrentThreadId()).ok()?;
        OLE_TARGET.set(hwnd);
        Some(Self(hook))
    }
}
impl Drop for CopyHook {
    fn drop(&mut self) {
        unsafe {
            let _ = UnhookWindowsHookEx(self.0);
        }
        OLE_TARGET.set(HWND::default());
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
            let hwnd = OLE_TARGET.get();
            if crate::desktop::host_lifetime::owns(hwnd) {
                let state = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State);
                if !state.click.active()
                    && state.inline_text.try_borrow().is_ok_and(|t| t.is_none())
                    && !crate::desktop::clipboard_input::is_edit_control(message.hwnd)
                {
                    let signal = state
                        .drag
                        .active
                        .try_borrow()
                        .ok()
                        .and_then(|active| active.clone());
                    if let Some(signal) = signal {
                        if message.lParam.0 & (1 << 30) == 0 {
                            state.drag.copy_requested.set(true);
                        }
                        signal.store(true, Ordering::Release);
                        message.message = WM_NULL;
                        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

pub(super) unsafe fn poll(hwnd: HWND, state: &State, held: bool) {
    poll_preview(hwnd, state, held, |path, cancel, preview| {
        // File publication/handle preparation may cross key release; do not start a new OLE gesture after the user already released the key.
        if GetAsyncKeyState(VK_LBUTTON.0 as i32) >= 0 {
            return Ok(());
        }
        crate::desktop::drag_transport::drag_export_snapshot(path, cancel, &preview)
            .map(|_| ())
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
        let _copy_hook = CopyHook::begin(hwnd);
        publish(path, signal, preview)
    })();
    if let Err(error) = result {
        eprintln!("native-drag: {error}");
    }
    if state.drag.copy_requested.replace(false) && IsWindow(Some(hwnd)).as_bool() {
        crate::desktop::copy_job::start(hwnd, state);
    }
}
