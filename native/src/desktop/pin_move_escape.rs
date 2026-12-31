//! Convert Esc and Ctrl+C during modal system dragging (`MoveSize`) in place so USER32's internal loop neither rolls back Esc nor swallows copy.
use std::cell::Cell;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetWindowLongPtrW, SetWindowsHookExW, UnhookWindowsHookEx, GWLP_USERDATA,
    HC_ACTION, HHOOK, MSG, PM_REMOVE, WH_GETMESSAGE, WM_CLOSE, WM_KEYDOWN,
};

thread_local! {
    static TARGET: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
}

pub(super) struct Guard(HHOOK);
impl Guard {
    pub(super) unsafe fn begin(hwnd: HWND) -> Result<Self> {
        let hook = SetWindowsHookExW(WH_GETMESSAGE, Some(filter), None, GetCurrentThreadId())?;
        TARGET.set(hwnd);
        Ok(Self(hook))
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            if let Err(error) = UnhookWindowsHookEx(self.0) {
                eprintln!("native-pin-move-escape: {error}");
            }
        }
        TARGET.set(HWND::default());
    }
}

unsafe extern "system" fn filter(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wp.0 == PM_REMOVE.0 as usize && lp.0 != 0 {
        let message = &mut *(lp.0 as *mut MSG);
        if message.message == WM_KEYDOWN {
            let hwnd = TARGET.get();
            if crate::desktop::host_lifetime::owns(hwnd) {
                let state = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const super::State);
                if message.wParam.0 == VK_ESCAPE.0 as usize {
                    if super::can_close_on_key(state, message.lParam) {
                        message.hwnd = hwnd;
                        message.message = WM_CLOSE;
                        message.wParam = WPARAM(0);
                        message.lParam = LPARAM(0);
                    }
                } else if message.wParam.0 == 0x43
                    && GetKeyState(VK_CONTROL.0 as i32) < 0
                    && GetKeyState(VK_MENU.0 as i32) >= 0
                    && !state.click.active()
                    && state.inline_text.borrow().is_none()
                    && !crate::desktop::clipboard_input::is_edit_control(message.hwnd)
                {
                    message.hwnd = hwnd;
                    message.message = crate::desktop::clipboard_input::MOVE_COPY;
                }
            }
        }
    }
    // Do not destroy windows or run copy work on the hook stack; let USER32's loop dispatch the rewritten message cleanly.
    CallNextHookEx(None, code, wp, lp)
}
