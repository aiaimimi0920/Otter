//! Preserve actual toolbar appearance while popups are open; original modal gates still own business exclusion, and open menus do not disable the entire bar.
use super::State;
use windows::core::{w, Result};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetPropW, GetWindow, GetWindowLongPtrW, RemovePropW, SetPropW,
    SetWindowLongPtrW, SetWindowsHookExW, UnhookWindowsHookEx, CWPSTRUCT, GWL_EXSTYLE, GWL_STYLE,
    GW_OWNER, HC_ACTION, HHOOK, WH_CALLWNDPROC, WM_SHOWWINDOW, WS_EX_COMPOSITED, WS_EX_TOOLWINDOW,
    WS_POPUP,
};

const ACTIVE: windows::core::PCWSTR = w!("Otter.EditStrip.PopupProjection");
pub(in super::super) unsafe fn active(state: &State) -> bool {
    GetPropW(state.tool_panel.get(), ACTIVE).0 == state as *const State as *mut _
}
struct Projection<'a> {
    state: &'a State,
    panel: HWND,
    hook: HHOOK,
}
// The pinned widget library paints the shell and its native child controls separately.
// Buffer that subtree before its first show, not the pin or the entire desktop.
unsafe extern "system" fn before_message(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lp.0 != 0 {
        let msg = &*(lp.0 as *const CWPSTRUCT);
        if msg.message == WM_SHOWWINDOW && msg.wParam.0 != 0 {
            let style = GetWindowLongPtrW(msg.hwnd, GWL_EXSTYLE);
            if GetWindowLongPtrW(msg.hwnd, GWL_STYLE) as u32 & WS_POPUP.0 != 0
                && style as u32 & WS_EX_TOOLWINDOW.0 != 0
                && GetWindow(msg.hwnd, GW_OWNER)
                    .is_ok_and(|owner| !GetPropW(owner, ACTIVE).is_invalid())
            {
                SetWindowLongPtrW(msg.hwnd, GWL_EXSTYLE, style | WS_EX_COMPOSITED.0 as isize);
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}
impl Drop for Projection<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = UnhookWindowsHookEx(self.hook);
            if self.state.tool_panel.get() == self.panel && active(self.state) {
                let _ = RemovePropW(self.panel, ACTIVE);
                super::strip::refresh(self.state);
            }
        }
    }
}
pub(in super::super) unsafe fn preserve<T>(
    state: &State,
    show: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let panel = state.tool_panel.get();
    SetPropW(panel, ACTIVE, Some(HANDLE(state as *const State as *mut _)))?;
    let hook = match SetWindowsHookExW(
        WH_CALLWNDPROC,
        Some(before_message),
        None,
        GetCurrentThreadId(),
    ) {
        Ok(hook) => hook,
        Err(error) => {
            let _ = RemovePropW(panel, ACTIVE);
            return Err(error);
        }
    };
    let _projection = Projection { state, panel, hook };
    show()
}
