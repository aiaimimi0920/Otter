//! Native EDITs operate on the menu thread, without transferring drag capture.
use super::*;
use windows::Win32::UI::{
    Controls::EM_SETSEL,
    Input::KeyboardAndMouse::{GetCapture, GetFocus, GetKeyState, SetFocus, VK_CONTROL},
    Shell::{DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass},
};

const ID: usize = 0x4f4544;

pub(crate) unsafe fn attach(edit: HWND) -> Result<()> {
    SetWindowSubclass(edit, Some(edit_proc), ID, 0).ok()
}

pub(crate) unsafe fn composing(edit: HWND) -> bool {
    let mut value = 0;
    GetWindowSubclass(edit, Some(edit_proc), ID, Some(&mut value)).as_bool() && value != 0
}

unsafe extern "system" fn edit_proc(
    edit: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    composing: usize,
) -> LRESULT {
    match msg {
        WM_IME_STARTCOMPOSITION | WM_IME_ENDCOMPOSITION | WM_KILLFOCUS => {
            let _ = SetWindowSubclass(
                edit,
                Some(edit_proc),
                id,
                usize::from(msg == WM_IME_STARTCOMPOSITION),
            );
        }
        WM_CHAR if wp.0 == 1 && composing == 0 => {
            SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(edit, Some(edit_proc), id);
        }
        _ => {}
    }
    DefSubclassProc(edit, msg, wp, lp)
}

impl SidePanel {
    // Only a registered edit of this tray menu can extend the foreground gate.
    unsafe fn owns_focus(&self, current: HWND) -> bool {
        self.edit.is_some_and(|(edit, root)| {
            !current.is_invalid()
                && GetFocus() == edit
                && GetAncestor(edit, GA_ROOT) == current
                && GetCapture() == root
                && GetWindowSubclass(edit, Some(edit_proc), ID, None).as_bool()
        })
    }

    pub(super) fn active(&self, root: HWND, foreground: HWND) -> bool {
        unsafe {
            let current = GetForegroundWindow();
            GetCapture() == root
                && (current == foreground || (foreground == root && self.owns_focus(current)))
        }
    }

    pub(crate) unsafe fn focus_edit(&mut self, edit: HWND) {
        if self.edit.is_none() {
            let root = GetCapture();
            if !root.is_invalid() && GetForegroundWindow() == root {
                self.edit = Some((edit, root));
                let _ = SetFocus(Some(edit));
            }
        }
    }

    pub(crate) fn release_edit(&mut self) {
        if self.edit.is_none() {
            return;
        }
        unsafe {
            let root = GetCapture();
            if !root.is_invalid() && self.owns_focus(GetForegroundWindow()) {
                let _ = SetFocus(Some(root));
            }
        }
        self.edit = None;
    }

    pub(super) unsafe fn dispatch_edit(&self, root: HWND, msg: &mut MSG) -> bool {
        let Some((edit, _)) = self.edit else {
            return false;
        };
        if (msg.hwnd != edit && msg.hwnd != root)
            || GetFocus() != edit
            || !matches!(msg.message, WM_KEYDOWN | WM_KEYUP | WM_CHAR)
        {
            return false;
        }
        // Let the IME finish/cancel its own candidate selection before interpreting
        // Enter, Escape or navigation as commands. Left/Right move the caret.
        if msg.message == WM_KEYDOWN
            && !composing(edit)
            && (matches!(msg.wParam.0, 13 | 27 | 0x12 | 0x79 | 0x26 | 0x28)
                || (msg.wParam.0 == 0x25 && GetWindowTextLengthW(edit) == 0)
                || (msg.wParam.0 == b'H' as usize && GetKeyState(VK_CONTROL.0 as i32) < 0))
        {
            return false;
        }
        msg.hwnd = edit;
        let _ = TranslateMessage(msg);
        DispatchMessageW(msg);
        true
    }
}
