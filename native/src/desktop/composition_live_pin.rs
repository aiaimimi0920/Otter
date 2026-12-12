//! Yellow corners select Live pins; local keys bypass source-input queues, and application single slots prepare edit snapshots.
use super::*;
use windows::Win32::UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*};

#[derive(Default)]
pub(super) struct Pin {
    pub selected: Cell<bool>,
    pub request: Cell<Option<(usize, isize, [u8; 256])>>,
    pub board: super::super::board::SharedLiveBoard,
    pub guide: super::super::chrome::GuideState,
}

impl State {
    pub(super) fn chrome_flags(&self) -> super::super::chrome::ChromeFlags {
        let hovered = self.pin.guide.corner_hovered.get();
        super::super::chrome::ChromeFlags {
            notice: self.watch.notice(),
            selected: self.pin.selected.get(),
            corner_hovered: hovered,
            show_guide: !self.pin.board.is_active()
                && (hovered || self.pin.guide.intro_visible.get()),
        }
    }
}

pub(super) unsafe fn arm_intro_guide(hwnd: HWND, state: &State) {
    let timer = SetTimer(
        Some(hwnd),
        super::super::chrome::LIVE_GUIDE_TIMER,
        3600,
        None,
    );
    state.pin.guide.intro_visible.set(timer != 0);
}

pub(super) unsafe fn sync_board_input(hwnd: HWND, state: &State) {
    if state.pin.board.blocks_source_input() {
        input::suspend(hwnd, state);
    } else {
        state.pin.selected.set(false);
        if !state.popup_noactivate.get() && IsWindowVisible(hwnd).as_bool() {
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        input::resume(state);
    }
}

pub(super) unsafe fn toggle_board(hwnd: HWND, state: &State) {
    state.pin.board.toggle(hwnd);
    sync_board_input(hwnd, state);
}

pub(super) unsafe fn observe_board_interrupt(hwnd: HWND, state: &State, message: u32, wp: WPARAM) {
    // Board drafts and source presses are separate owners on the same HWND.
    // Retire board capture first, then let the ordinary input lifecycle run.
    if matches!(
        message,
        WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS | WM_ENTERMENULOOP
    ) || (message == WM_ACTIVATE && wp.0 & 0xffff == WA_INACTIVE as usize)
        || (message == WM_SIZE && wp.0 == SIZE_MINIMIZED as usize)
        || (message == WM_SHOWWINDOW && wp.0 == 0)
    {
        state.pin.board.cancel_pointer(hwnd);
    }
}

pub(super) unsafe fn board_input(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> bool {
    // The intro timer is one-shot even if group input was blocked in the meantime.
    if msg == WM_TIMER && wp.0 == super::super::chrome::LIVE_GUIDE_TIMER {
        let _ = KillTimer(Some(hwnd), super::super::chrome::LIVE_GUIDE_TIMER);
        if state.pin.guide.intro_visible.replace(false) {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        return true;
    }
    if state.closed.get() || state.group_locked.get() || state.group_hidden.get() {
        return false;
    }
    if msg == WM_TIMER && wp.0 == super::super::board::LIVE_BOARD_TIMER {
        state.pin.board.on_timer(hwnd);
        return true;
    }
    if !state.pin.board.is_active() {
        if msg == WM_SETCURSOR && (lp.0 & 0xffff) == HTCLIENT as isize {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok() && ScreenToClient(hwnd, &mut pt).as_bool() {
                let packed = LPARAM(
                    (u32::from(pt.x as i16 as u16) | (u32::from(pt.y as i16 as u16) << 16))
                        as isize,
                );
                if menu::corner(hwnd, state, packed) {
                    if let Ok(cur) = LoadCursorW(None, IDC_SIZEALL) {
                        SetCursor(Some(cur));
                        return true;
                    }
                }
            }
        } else if msg == WM_MOUSEMOVE {
            let hot = menu::corner(hwnd, state, lp);
            if state.pin.guide.corner_hovered.replace(hot) != hot {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        } else if msg == WM_MOUSELEAVE && state.pin.guide.corner_hovered.replace(false) {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
    if msg == crate::desktop::overlay_board_text::INLINE_EDIT_MSG {
        return state.pin.board.on_inline_msg(hwnd, wp, lp);
    }
    if msg == crate::desktop::overlay_board_strip::STRIP_EXEC_MSG {
        let permitted =
            || !state.closed.get() && !state.group_locked.get() && !state.group_hidden.get();
        let handled = state.pin.board.on_strip_exec(hwnd, wp, lp, permitted);
        if handled && permitted() {
            sync_board_input(hwnd, state);
        }
        return handled;
    }
    if !state.pin.board.is_active() || state.drag.get().is_some() {
        return false;
    }
    let Ok(rect) = local::client_rect(hwnd) else {
        return false;
    };
    let size = [rect.width, rect.height];
    let source_size = state
        .host
        .borrow()
        .as_ref()
        .and_then(Host::source_dimensions)
        .unwrap_or(size);
    let consumed = state
        .pin
        .board
        .handle_input(hwnd, size, source_size, msg, wp, lp);
    if consumed {
        sync_board_input(hwnd, state);
        if msg == WM_LBUTTONDOWN && !state.popup_noactivate.get() && IsWindowVisible(hwnd).as_bool()
        {
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
    }
    consumed
}
pub(super) unsafe fn select(hwnd: HWND, state: &State) {
    if !state.pin.selected.replace(true) {
        input::suspend(hwnd, state);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    let _ = SetForegroundWindow(hwnd);
    let _ = SetFocus(Some(hwnd));
}
pub(super) unsafe fn handle(hwnd: HWND, state: &State, msg: u32, wp: WPARAM, lp: LPARAM) -> bool {
    if !state.pin.selected.get() || state.closed.get() || state.group_locked.get() {
        return false;
    }
    if msg == WM_KEYDOWN {
        if lp.0 & (1 << 30) == 0 {
            if wp.0 == VK_ESCAPE.0 as usize {
                if ![VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
                    .iter()
                    .any(|key| GetKeyState(key.0 as i32) < 0)
                {
                    SendMessageW(hwnd, WM_CLOSE, None, None);
                }
            } else if !matches!(wp.0, 0x10..=0x12 | 0x5b | 0x5c) {
                let mut keys = [0; 256];
                if GetKeyboardState(&mut keys).is_ok() {
                    local::drag::cancel(hwnd, state);
                    state.pin.request.set(Some((wp.0, lp.0, keys)));
                }
            }
        }
        return true;
    }
    matches!(msg, WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP)
}
impl LiveWindow {
    pub(in crate::desktop) fn apply_pin(
        &self,
        rect: &RECT,
        opacity: f32,
        editor: crate::editor::Editor,
    ) -> Result<()> {
        self.state.opacity.set(opacity);
        self.state.with_host(|host| {
            host.set_pin_editor(editor);
            Ok(())
        })?;
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        }
    }
    pub(in crate::desktop) fn take_pin_request(&self) -> Option<(usize, isize, [u8; 256])> {
        self.state.pin.request.take()
    }
    pub(in crate::desktop) fn pin_editing(&self, editing: bool) {
        unsafe {
            input::suspend(self.hwnd, &self.state);
            let _ = ShowWindow(self.hwnd, if editing { SW_HIDE } else { SW_SHOWNOACTIVATE });
        }
    }
    pub(in crate::desktop) fn resume_source(&self) {
        self.state.pin.selected.set(false);
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.hwnd));
        }
    }
}
