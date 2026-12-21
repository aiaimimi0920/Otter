//! Menus and close keys for frameless Live; reuse the original system menu and revalidate HWND ownership after modal exit.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
const REGION_BOARD: usize = 0x1e10;
pub(in crate::desktop::composition::live) const TOPMOST_CMD: usize = 0x1e70;

pub(in crate::desktop::composition::live) unsafe fn is_topmost(hwnd: HWND) -> bool {
    !hwnd.0.is_null() && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0
}

unsafe fn sync_topmost_check(hwnd: HWND) {
    let checked = if is_topmost(hwnd) {
        MF_CHECKED
    } else {
        MF_UNCHECKED
    };
    let _ = CheckMenuItem(
        GetSystemMenu(hwnd, false),
        TOPMOST_CMD as u32,
        (MF_BYCOMMAND | checked).0,
    );
}

impl LiveWindow {
    pub(in crate::desktop) fn install_region_board(
        &self,
        observer: crate::live_frames::Observer<Texture>,
    ) -> Result<()> {
        unsafe {
            AppendMenuW(
                GetSystemMenu(self.hwnd, false),
                MF_STRING,
                REGION_BOARD,
                &windows::core::HSTRING::from(crate::ui_text::text("board-region-local")),
            )?;
        }
        self.state.region_board.replace(Some(observer));
        Ok(())
    }
}
pub(super) unsafe fn install(hwnd: HWND) -> Result<()> {
    let menu = GetSystemMenu(hwnd, false);
    for (command, label) in [
        (
            super::super::board::LIVE_BOARD_CMD,
            &windows::core::HSTRING::from(crate::ui_text::text("live-board-menu")),
        ),
        (
            TOPMOST_CMD,
            &windows::core::HSTRING::from(crate::ui_text::text("live-menu-topmost")),
        ),
        (
            0x1f90,
            &windows::core::HSTRING::from(crate::ui_text::text("integration-disconnect-live")),
        ),
        (
            0x1fa0,
            &windows::core::HSTRING::from(crate::ui_text::text("integration-create-live-link")),
        ),
        (
            0x1fb0,
            &windows::core::HSTRING::from(crate::ui_text::text("integration-refresh-live-links")),
        ),
        (
            0x1fe0,
            &windows::core::HSTRING::from(crate::ui_text::text("integration-stop-live-keep-frame")),
        ),
        (
            0x1fd0,
            &windows::core::HSTRING::from(crate::ui_text::text("integration-close-live-recycle")),
        ),
        (
            0x1fc0,
            &windows::core::HSTRING::from(crate::ui_text::text("integration-discard-live")),
        ),
    ] {
        AppendMenuW(menu, MF_STRING, command, label)?;
    }
    sync_topmost_check(hwnd);
    Ok(())
}
pub(super) unsafe fn corner(hwnd: HWND, state: &State, lp: LPARAM) -> bool {
    if !crate::desktop::application::chrome::live_frame(&state.chrome) {
        return false;
    }
    let Ok(rect) = local::client_rect(hwnd) else {
        return false;
    };
    let size = D2D_SIZE_U {
        width: rect.width,
        height: rect.height,
    };
    if state
        .host
        .borrow()
        .as_ref()
        .and_then(|host| host.presented_viewport([size.width, size.height]))
        .is_none()
    {
        return false;
    }
    super::super::chrome::hit(
        size,
        (lp.0 as u16 as i16 as f32, (lp.0 >> 16) as u16 as i16 as f32),
    )
}
pub(super) unsafe fn handle(
    hwnd: HWND,
    state: &State,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> bool {
    if message == WM_SYSCOMMAND && wp.0 & 0xfff0 == TOPMOST_CMD {
        if !state.closed.get()
            && !state.popup.get()
            && !state.group_hidden.get()
            && !state.group_locked.get()
            && !state.menu_open.get()
        {
            let band = if is_topmost(hwnd) {
                HWND_NOTOPMOST
            } else {
                HWND_TOPMOST
            };
            if let Err(error) = SetWindowPos(
                hwnd,
                Some(band),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            ) {
                eprintln!("native-live-menu: topmost toggle failed: {error}");
            } else if !state.closed.get() {
                sync_topmost_check(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        return true;
    }
    if watch::handle(hwnd, state, message, wp) {
        return true;
    }
    if message == WM_SYSCOMMAND && wp.0 == REGION_BOARD {
        if state.publication.idle_for_local_board()
            && !state.closed.get()
            && !state.group_hidden.get()
            && !state.group_locked.get()
        {
            let observer = state.region_board.borrow().clone();
            if let Some(observer) = observer {
                crate::desktop::whiteboard_overlay::region::open(hwnd, observer);
            }
        }
        return true;
    }
    if message == WM_SYSCOMMAND && wp.0 == crate::desktop::application::chrome::ports::LIVE_COMMAND
    {
        input::cancel(hwnd, state);
        crate::desktop::application::chrome::ports::request(&state.chrome, hwnd);
        return true;
    }
    if message == WM_SYSCOMMAND && (wp.0 & 0xfff0) == super::super::board::LIVE_BOARD_CMD {
        if !state.closed.get() && !state.group_hidden.get() && !state.group_locked.get() {
            super::pin::toggle_board(hwnd, state);
        }
        return true;
    }
    let alt = message == WM_SYSKEYDOWN
        && local::pressed(VK_MENU)
        && !local::pressed(VK_CONTROL)
        && !local::pressed(VK_SHIFT)
        && !local::pressed(VK_LWIN)
        && !local::pressed(VK_RWIN);
    if alt && wp.0 == usize::from(b'B') {
        if !state.closed.get() && !state.group_hidden.get() && !state.group_locked.get() {
            super::pin::toggle_board(hwnd, state);
        }
        return true;
    }
    if alt && wp.0 == VK_DELETE.0 as usize {
        local::drag::cancel(hwnd, state);
        input::cancel(hwnd, state);
        if !state.closed.get() {
            SendMessageW(hwnd, WM_CLOSE, None, None);
        }
        return true;
    }
    if (alt && wp.0 == VK_SPACE.0 as usize)
        || (state.drag.get().is_none() && message == WM_RBUTTONUP && corner(hwnd, state, lp))
    {
        show_themed(hwnd, state);
        return true;
    }
    // Right-clicking yellow corners belongs to the menu; never send an isolated down to the source window.
    if state.drag.get().is_none() && message == WM_RBUTTONDOWN && corner(hwnd, state, lp) {
        input::suspend(hwnd, state);
        return true;
    }
    false
}
pub(super) fn streamlined_items(hwnd: HWND, state: &State) -> Vec<crate::native_menu::Item> {
    let tr = crate::ui_text::text;
    let entry =
        |command: usize, label: &str, enabled: bool, checked: bool| crate::native_menu::Item {
            delete: None,
            preview: None,
            thumbnail: None,
            accent: None,
            command,
            label: label.to_owned(),
            enabled,
            checked,
            radio: false,
            default: false,
            separator: false,
            children: None,
        };
    let sep = || crate::native_menu::Item {
        delete: None,
        preview: None,
        thumbnail: None,
        accent: None,
        command: 0,
        label: String::new(),
        enabled: false,
        checked: false,
        radio: false,
        default: false,
        separator: true,
        children: None,
    };
    let mut items = Vec::with_capacity(9);
    {
        let inp = state.input.borrow();
        if inp.allowed && !inp.remote {
            let label = if inp.failed {
                tr("integration-source-control-failed")
            } else {
                tr("live-menu-control-source")
            };
            let active = inp.enabled || (inp.desired && !inp.failed);
            let enabled = inp.desired || !state.pin.board.blocks_source_input();
            items.push(entry(input::TOGGLE, label, enabled, active));
        }
    }
    let unlocked = !state.group_locked.get() && !state.group_hidden.get();
    items.push(entry(
        super::super::board::LIVE_BOARD_CMD,
        tr("live-board-menu"),
        unlocked,
        state.pin.board.is_active(),
    ));
    watch::append(state, &mut items, entry);
    items.push(entry(
        TOPMOST_CMD,
        tr("live-menu-topmost"),
        unlocked,
        unsafe { is_topmost(hwnd) },
    ));
    if let Some(group_sub) = groups::menu_item(state) {
        items.push(group_sub);
    }
    items.push(sep());
    items.push(entry(0x1fe0, tr("live-menu-freeze-pin"), unlocked, false));
    items.push(sep());
    items.push(entry(0x1fd0, tr("live-menu-close-recycle"), true, false));
    items.push(entry(0x1fc0, tr("live-menu-discard"), true, false));
    items
}

unsafe fn show_themed(hwnd: HWND, state: &State) {
    let items = streamlined_items(hwnd, state);
    show_with(hwnd, state, |_| {
        if !IsWindowVisible(hwnd).as_bool() {
            return 0;
        }
        let mut point = POINT::default();
        if GetCursorPos(&mut point).is_err() {
            return 0;
        }
        crate::native_menu::cascade::track_auto_width(hwnd, items, point)
            .ok()
            .flatten()
            .unwrap_or(0)
    });
}

unsafe fn show_with(hwnd: HWND, state: &State, select: impl FnOnce(HMENU) -> usize) {
    if state.menu_open.replace(true) {
        return;
    }
    local::drag::cancel(hwnd, state);
    input::suspend(hwnd, state);
    let command = if state.closed.get() {
        0
    } else {
        select(GetSystemMenu(hwnd, false))
    };
    state.menu_open.set(false);
    if command != 0
        && !state.closed.get()
        && GetWindowLongPtrW(hwnd, GWLP_USERDATA) == state as *const State as isize
    {
        SendMessageW(hwnd, WM_SYSCOMMAND, Some(WPARAM(command)), None);
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
#[path = "composition_live_menu_tests.rs"]
mod tests;
