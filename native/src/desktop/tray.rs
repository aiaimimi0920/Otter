//! Resident/on-demand tray owner; establish recovery before hiding, and restore hidden windows if Explorer restart installation fails.
use super::State;
use crate::desktop::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use std::cell::Cell;
use windows::core::{w, Error, Result};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETFOCUS, NIM_SETVERSION, NIN_SELECT, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
    NOTIFY_ICON_MESSAGE,
};

pub(super) const COMMAND: usize = 0x1047;
#[path = "tray_actions.rs"]
pub(super) mod actions;
#[path = "tray_capture_delay.rs"]
mod delay;
#[path = "tray_groups.rs"]
pub(in crate::desktop) mod groups;
#[path = "tray_language.rs"]
mod language;
#[path = "tray_startup.rs"]
mod startup;
const CALLBACK: u32 = WM_APP + 91;
const ID: u32 = 1;
// Windows SDK shellapi.h: NIN_KEYSELECT = NIN_SELECT | NINF_KEY。
// windows 0.60 does not export this macro.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
#[derive(Default)]
pub(super) struct Tray {
    pub(super) pending: Cell<Option<WPARAM>>,
    installed: Cell<bool>,
    pub(super) recovery: std::rc::Rc<Cell<bool>>,
    pub(super) clear_pins: std::rc::Rc<Cell<bool>>,
    resident: Cell<bool>,
    hidden: Cell<bool>,
    // Group filters must not revive a pin that the user independently sent to the tray.
    pub(super) hidden_by_group: Cell<bool>,
    panel_visible: Cell<bool>,
    restarted: Cell<u32>,
    empty_fallback: Cell<bool>,
}

pub(super) fn is_resident(state: &State) -> bool {
    state.tray.resident.get()
}
pub(super) fn recovery_installed(state: &State) -> bool {
    state.tray.recovery.get()
}
/// Retain an operable entry only if Shell installation fails and the empty host has no registered capture keys.
pub(super) unsafe fn expose_empty_host(hwnd: HWND, state: &State) {
    if state.global_capture.get()
        || state.session_end.paused()
        || state.group_hidden.get()
        || !state.lifetime.is_sole_host()
        || !IsWindow(Some(hwnd)).as_bool()
        || IsWindowVisible(hwnd).as_bool()
    {
        return;
    }
    if empty_host(state) {
        state.tray.empty_fallback.set(true);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}
fn empty_host(state: &State) -> bool {
    let canvas = state.canvas.borrow();
    !canvas.pinned && canvas.image.is_none()
}
pub(super) unsafe fn start(hwnd: HWND, state: &State) -> Result<()> {
    start_with(state, || install(hwnd, state))
}
pub(super) fn start_with(state: &State, install: impl FnOnce() -> Result<()>) -> Result<()> {
    // Separate resident ownership from system-installation results; log failure once, never repeating Shell requests per message.
    // TaskbarCreated still reinstalls, so Explorer not yet being ready does not remove later recovery eligibility.
    if state.tray.resident.replace(true) {
        return Ok(());
    }
    install()
}

fn install_with(
    installed: &Cell<bool>,
    mut notify: impl FnMut(NOTIFY_ICON_MESSAGE) -> bool,
) -> Result<()> {
    if installed.get() {
        if !notify(NIM_DELETE) {
            return Err(Error::new(E_FAIL, "Cannot remove previous tray icon"));
        }
        installed.set(false);
    }
    if !notify(NIM_ADD) {
        return Err(Error::new(E_FAIL, "Cannot add tray icon"));
    }
    installed.set(true);
    if !notify(NIM_SETVERSION) {
        if notify(NIM_DELETE) {
            installed.set(false);
        }
        return Err(Error::new(E_FAIL, "Cannot set tray callback version"));
    }
    Ok(())
}

unsafe fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ID,
        ..Default::default()
    }
}
unsafe fn install(hwnd: HWND, state: &State) -> Result<()> {
    if state.tray.resident.get() {
        state.tray.recovery.set(false);
    }
    let message = RegisterWindowMessageW(w!("TaskbarCreated"));
    if message == 0 {
        return Err(Error::from_win32());
    }
    state.tray.restarted.set(message);
    let mut icon = data(hwnd);
    icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    icon.uCallbackMessage = CALLBACK;
    // Borrow the host branding icon; run_window's icon owner outlives window/tray cleanup.
    icon.hIcon =
        HICON(SendMessageW(hwnd, WM_GETICON, Some(WPARAM(ICON_SMALL as usize)), None).0 as *mut _);
    if icon.hIcon.is_invalid() {
        return Err(Error::new(E_FAIL, "Host icon unavailable"));
    }
    for (slot, character) in icon
        .szTip
        .iter_mut()
        .zip(crate::ui_text::text("tray-tooltip").encode_utf16())
    {
        *slot = character;
    }
    icon.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    install_with(&state.tray.installed, |message| {
        Shell_NotifyIconW(message, &icon).as_bool()
    })?;
    if state.tray.resident.get() {
        state.tray.recovery.set(true);
    }
    Ok(())
}
pub(super) unsafe fn refresh_language(hwnd: HWND, state: &State) {
    if !state.tray.installed.get() {
        return;
    }
    let mut icon = data(hwnd);
    icon.uFlags = NIF_TIP | NIF_SHOWTIP;
    for (slot, character) in icon
        .szTip
        .iter_mut()
        .zip(crate::ui_text::text("tray-tooltip").encode_utf16())
    {
        *slot = character;
    }
    if !Shell_NotifyIconW(NIM_MODIFY, &icon).as_bool() {
        eprintln!("native-tray-language: Cannot update tray tooltip");
    }
}
unsafe fn remove(hwnd: HWND, state: &State) {
    if state.tray.resident.get() {
        state.tray.recovery.set(false);
    }
    if state.tray.installed.get() {
        if Shell_NotifyIconW(NIM_DELETE, &data(hwnd)).as_bool() {
            state.tray.installed.set(false);
        } else {
            eprintln!("native-tray: Cannot remove tray icon");
        }
    }
}
pub(super) unsafe fn hide(hwnd: HWND, state: &State) -> Result<()> {
    hide_with(hwnd, state, || install(hwnd, state))
}
pub(super) fn is_hidden(state: &State) -> bool {
    state.tray.hidden.get()
}
pub(super) unsafe fn hide_with(
    hwnd: HWND,
    state: &State,
    install: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if state.file_dialog.get() || state.tray.hidden.get() {
        return Ok(());
    }
    install()?;
    state
        .tray
        .panel_visible
        .set(state.shake.panel.get() || IsWindowVisible(state.tool_panel.get()).as_bool());
    state.tray.hidden.set(true);
    // Close parameter panels on demand without reopening on tray/group restoration, avoiding floating panels or revived drafts while hidden.
    state.parameters_ui.close.set(true);
    let _ = ShowWindow(state.parameters_ui.window(), SW_HIDE);
    let _ = ShowWindow(state.tool_panel.get(), SW_HIDE);
    let _ = ShowWindow(hwnd, SW_HIDE);
    super::pin_edge_hide::clear(hwnd, state);
    state.canvas.borrow_mut().discard_device();
    Ok(())
}
pub(super) unsafe fn restore(hwnd: HWND, state: &State) {
    if state.group_hidden.get() {
        let id = state.group_id.borrow().clone();
        if let Some(id) = id {
            // Modal state/existing requests may reject enqueueing; restore at least the current window so not all recovery entries are lost.
            if state.file_dialog.get() || state.group_request.borrow().is_some() {
                restore_window(hwnd, state);
                return;
            }
            if let Err(error) = super::group_menu::queue(
                hwnd,
                state,
                super::group_menu::Request::SetHidden(id, false),
            ) {
                eprintln!("native-group-restore: {error}");
                restore_window(hwnd, state);
            } else {
                state.tray.hidden_by_group.set(true);
            }
            return;
        }
    }
    restore_window(hwnd, state);
}
pub(super) unsafe fn restore_window(hwnd: HWND, state: &State) {
    restore_with(
        hwnd,
        state,
        |window, show| {
            let _ = ShowWindow(window, show);
        },
        |window| {
            let _ = SetForegroundWindow(window);
        },
    );
}
pub(super) unsafe fn restore_window_noactivate(hwnd: HWND, state: &State) {
    restore_with(
        hwnd,
        state,
        |window, _| {
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        },
        |_| {},
    );
}
pub(super) unsafe fn restore_with(
    hwnd: HWND,
    state: &State,
    mut show: impl FnMut(HWND, SHOW_WINDOW_CMD),
    foreground: impl FnOnce(HWND),
) {
    if !state.tray.hidden.replace(false) || !IsWindow(Some(hwnd)).as_bool() {
        return;
    }
    state.tray.hidden_by_group.set(false);
    let panel = state.tray.panel_visible.replace(false);
    if state.shake.hidden.get() {
        state.shake.panel.set(panel);
    } else {
        show(hwnd, SW_RESTORE);
        if panel {
            show(state.tool_panel.get(), SW_SHOWNOACTIVATE);
            super::pin_ai_spatial::follow(hwnd, state);
        }
        foreground(hwnd);
    }
    if !state.tray.resident.get() {
        remove(hwnd, state);
    }
}

unsafe fn activate(hwnd: HWND, state: &State) {
    // Keep an independent recovery route when the user's global shortcut is unbound.
    // Recover without activating a pin, including when this is the empty resident host.
    let pass = &state.click.signals;
    if pass.enabled.get() || pass.count.get() != 0 {
        pass.all.set(true);
        return;
    }
    // Empty hosts carry only tray/hotkeys; imageless Art still retains recall eligibility via pinned.
    if empty_host(state) || state.shake.hidden.get() {
        return;
    }
    if state.tray.hidden.get() {
        restore(hwnd, state);
    } else if IsWindow(Some(hwnd)).as_bool() {
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn restarted_with(state: &State, install: impl FnOnce() -> Result<()>, recover: impl FnOnce()) {
    state.tray.installed.set(false);
    if state.tray.resident.get() || state.tray.hidden.get() {
        if let Err(error) = install() {
            eprintln!("native-tray-restart: {error}");
            recover();
        }
    }
}

struct Menu(HMENU);
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "tray_history.rs"]
mod history;
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}
const PREFERENCES: usize = 3;
const HIDE_DESKTOP_ICONS: usize = 4;

unsafe fn build_menu(state: &State) -> Result<(Menu, Option<crate::autostart::Status>)> {
    let menu = Menu(CreatePopupMenu()?);
    actions::append(menu.0, state)?;
    groups::append(menu.0, state)?;
    AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?;
    AppendMenuW(
        menu.0,
        MF_STRING
            | if super::desktop_icons::is_manually_hidden() {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            },
        HIDE_DESKTOP_ICONS,
        &windows::core::HSTRING::from(crate::ui_text::text("tray-hide-desktop-icons")),
    )?;
    AppendMenuW(
        menu.0,
        MF_STRING
            | if !super::reference_ui::preferences_available(state) {
                MF_GRAYED
            } else {
                MF_ENABLED
            },
        PREFERENCES,
        &windows::core::HSTRING::from(crate::ui_text::text("tray-preferences")),
    )?;
    language::append(menu.0)?;
    let startup = startup::append(menu.0)?;
    AppendMenuW(
        menu.0,
        MF_STRING,
        2,
        &windows::core::HSTRING::from(crate::ui_text::text("tray-exit")),
    )?;
    Ok((menu, startup))
}
pub(super) struct Prepared {
    pub contents: super::popup_menu::Contents,
    pub pending: super::context_menu::Pending,
    pub panel: super::tray_library_flyout::Panel,
    pub finish: Finish,
}
pub(super) struct Finish {
    startup: Option<crate::autostart::Status>,
    receive_target: super::device_authorization_ui::settings::Snapshot,
    point: POINT,
}
pub(super) unsafe fn prepare(state: &State, position: WPARAM) -> Result<Prepared> {
    let (menu, startup) = build_menu(state)?;
    let mut point = POINT {
        x: position.0 as i16 as i32,
        y: (position.0 >> 16) as i16 as i32,
    };
    if point.x == -1 && point.y == -1 {
        GetCursorPos(&mut point)?;
    }
    let target = super::popup_menu::target::MenuTarget::capture(&state.canvas.borrow());
    let receive_target = super::device_authorization_ui::settings::Snapshot::capture(state);
    Ok(Prepared {
        contents: super::popup_menu::contents(state, menu.0, true)?,
        pending: super::context_menu::Pending {
            origin: state.unit_id.clone(),
            target,
            point,
        },
        panel: super::tray_library_flyout::Panel::new(state),
        finish: Finish {
            startup,
            receive_target,
            point,
        },
    })
}
pub(super) unsafe fn finish(
    hwnd: HWND,
    state: &State,
    Finish {
        startup,
        receive_target,
        point,
    }: Finish,
    command: usize,
) -> Result<()> {
    if IsWindow(Some(hwnd)).as_bool() {
        if super::tool_panel_availability::global_capture(command) {
            windows::Win32::Graphics::Dwm::DwmFlush()?;
            if !state.lifetime.owns(hwnd) || state.exit_requested.get() || state.modals.blocked() {
                return Ok(());
            }
        }
        match command {
            1 => activate(hwnd, state),
            2 => {
                super::application::request_exit(hwnd, state)?;
            }
            PREFERENCES => {
                super::reference_ui::preferences_at(
                    hwnd,
                    state,
                    super::preferences_dialog::Page::General,
                    Some(point),
                )?;
            }
            HIDE_DESKTOP_ICONS => {
                super::desktop_icons::toggle_manual();
            }
            startup::COMMAND => startup::execute(hwnd, state, startup),
            id if super::device_authorization_ui::policy::handles(id)
                || super::device_authorization_ui::compute::handles(id) =>
            {
                if state.lifetime.owns(hwnd)
                    && !state.modals.blocked()
                    && !state.exit_requested.get()
                    && receive_target.same_inputs(state)
                {
                    super::device_authorization_ui::execute(hwnd, state, id)?;
                }
            }
            _ => {
                if !groups::execute(hwnd, state, command)?
                    && !delay::execute(hwnd, state, command)?
                    && !language::execute(hwnd, state, command)?
                    && !actions::execute(hwnd, state, command)?
                {
                    let _ = Shell_NotifyIconW(NIM_SETFOCUS, &data(hwnd));
                }
            }
        }
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    }
    Ok(())
}
fn event(lp: LPARAM) -> Option<u32> {
    ((lp.0 as u32 >> 16) == ID).then_some(lp.0 as u32 & 0xffff)
}
pub(super) unsafe fn dispatch(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Option<LRESULT> {
    // Title-bar closure requests normal exit only for the sole blank fallback host; final commit may still destroy it with WM_CLOSE.
    if msg == WM_SYSCOMMAND
        && wp.0 & 0xfff0 == SC_CLOSE as usize
        && state.tray.empty_fallback.get()
        && !state.session_end.paused()
        && state.lifetime.is_sole_host()
        && empty_host(state)
    {
        if let Err(error) = super::application::request_exit(hwnd, state) {
            eprintln!("native-tray-fallback-exit: {error}");
        }
        return Some(LRESULT(0));
    }
    if msg == WM_DESTROY {
        remove(hwnd, state);
        return None;
    }
    if state.tray.restarted.get() != 0 && msg == state.tray.restarted.get() {
        restarted_with(
            state,
            || install(hwnd, state),
            || {
                super::capture_countdown::cancel();
                if state.tray.hidden.get() {
                    restore(hwnd, state);
                } else {
                    expose_empty_host(hwnd, state);
                }
            },
        );
        return Some(LRESULT(0));
    }
    if msg != CALLBACK {
        return None;
    }
    if state.tray.installed.get() {
        match event(lp) {
            Some(NIN_SELECT | NIN_KEYSELECT) => activate(hwnd, state),
            Some(WM_CONTEXTMENU) => {
                if !state.modals.blocked() && !state.exit_requested.get() {
                    state.tray.pending.set(Some(wp));
                    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                }
            }
            _ => {}
        }
    }
    Some(LRESULT(0))
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "tray_resident_tests.rs"]
mod resident_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "tray_menu_tests.rs"]
mod tests;
