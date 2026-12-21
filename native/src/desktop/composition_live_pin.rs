//! Yellow corners select Live pins; local keys bypass source-input queues, and application single slots prepare edit snapshots.
use super::*;
use windows::Win32::UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*};

#[path = "composition_live_edge_hide.rs"]
pub(super) mod edge_hide;

#[derive(Default)]
pub(super) struct Pin {
    pub selected: Cell<bool>,
    pub request: Cell<Option<(usize, isize, [u8; 256])>>,
    pub board: super::super::board::SharedLiveBoard,
    pub corner_hovered: Cell<bool>,
    pub edge_hide: edge_hide::LiveEdgeHide,
}

impl Pin {
    pub(super) unsafe fn stop(&self, hwnd: HWND) {
        self.board.stop(hwnd);
        self.edge_hide.stop(hwnd);
    }
}

impl State {
    pub(super) fn chrome_flags(&self, hwnd: HWND) -> super::super::chrome::ChromeFlags {
        super::super::chrome::ChromeFlags {
            alert: self.watch.alert(std::time::Instant::now()),
            armed: self.watch.armed(),
            dpi: unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96) },
            selected: self.pin.selected.get(),
            corner_hovered: self.pin.corner_hovered.get(),
            unpinned_topmost: !hwnd.0.is_null() && !unsafe { super::menu::is_topmost(hwnd) },
        }
    }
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
    if (msg == WM_MOUSELEAVE || (msg == WM_SHOWWINDOW && wp.0 == 0))
        && state.pin.corner_hovered.replace(false)
    {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    if state.closed.get() || state.group_locked.get() || state.group_hidden.get() {
        return false;
    }
    if edge_hide::handle(hwnd, state, msg, wp) {
        return true;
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
            if state.pin.corner_hovered.replace(hot) != hot {
                // Source input can be disabled, so its hover tracker may never run.
                if hot && IsWindowVisible(hwnd).as_bool() {
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        ..Default::default()
                    });
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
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
pub(super) unsafe fn queue_key(
    hwnd: HWND,
    state: &State,
    wp: WPARAM,
    lp: LPARAM,
    select_drag: bool,
) {
    // Capture the original modifiers before ReleaseCapture/SetFocus can reenter
    // and change the input queue (notably Ctrl+C on a topmost Live drag).
    let mut keys = [0; 256];
    let captured = GetKeyboardState(&mut keys).is_ok();
    local::drag::cancel(hwnd, state);
    if select_drag && !state.closed.get() && !state.group_locked.get() && !state.group_hidden.get()
    {
        select(hwnd, state);
    }
    if captured
        && lp.0 & (1 << 30) == 0
        && state.pin.selected.get()
        && !state.closed.get()
        && !state.group_locked.get()
        && !state.group_hidden.get()
    {
        state.pin.request.set(Some((wp.0, lp.0, keys)));
    }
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
            } else if GetKeyState(VK_LWIN.0 as i32) >= 0
                && GetKeyState(VK_RWIN.0 as i32) >= 0
                && u8::try_from(wp.0).ok().is_some_and(|vk| {
                    let modifiers = [
                        (VK_MENU, crate::shortcut_policy::ALT),
                        (VK_CONTROL, crate::shortcut_policy::CTRL),
                        (VK_SHIFT, crate::shortcut_policy::SHIFT),
                    ]
                    .iter()
                    .fold(0, |bits, (k, bit)| {
                        if GetKeyState(k.0 as i32) < 0 {
                            bits | bit
                        } else {
                            bits
                        }
                    });
                    state.groups.borrow().new_group_chord
                        == Some(crate::shortcut_policy::Chord { key: vk, modifiers })
                })
            {
                super::groups::queue(state, super::groups::CREATE);
                let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            } else if !matches!(wp.0, 0x10..=0x12 | 0x5b | 0x5c) {
                queue_key(hwnd, state, wp, lp, false);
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
            self.state.sync_watch_halo(self.hwnd);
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
