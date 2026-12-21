//! Tray menu pin-group flyout anchor (`tray_groups_flyout`) and resident-aware group-switch hiding.
use super::*;
use crate::desktop::application::group_switch;

/// A restored group can suppress the first show without ever going through hide_with.
/// Never claim a pin that was already sent to the tray independently.
pub(in crate::desktop) fn defer_initial_show(state: &State, pinned: bool) {
    if !state.tray.hidden.replace(true) {
        state.tray.hidden_by_group.set(true);
        state.tray.panel_visible.set(!pinned);
    }
}

/// Avoid spawning duplicate per-pin tray icons when the resident tray icon is already installed.
pub(in crate::desktop) unsafe fn hide_for_group_switch(hwnd: HWND, state: &State) -> Result<()> {
    if is_hidden(state) {
        return Ok(());
    }
    if state.file_dialog.get() {
        return Err(Error::new(
            windows::Win32::Foundation::E_ABORT,
            "Pin file dialog is active",
        ));
    }
    if recovery_installed(state) {
        hide_with(hwnd, state, || Ok(()))?;
    } else {
        hide(hwnd, state)?;
    }
    state.tray.hidden_by_group.set(true);
    Ok(())
}

pub(super) unsafe fn append(menu: HMENU, _state: &State) -> Result<()> {
    let child = Menu(CreatePopupMenu()?);
    AppendMenuW(
        child.0,
        MF_STRING,
        crate::desktop::tray_library_flyout::GROUPS_CMD,
        &windows::core::HSTRING::from(crate::ui_text::text("common-loading")),
    )?;
    AppendMenuW(
        menu,
        MF_POPUP,
        child.0 .0 as usize,
        &windows::core::HSTRING::from(crate::ui_text::text("tray-groups-menu")),
    )?;
    std::mem::forget(child);
    Ok(())
}

pub(super) unsafe fn execute(hwnd: HWND, state: &State, command: usize) -> Result<bool> {
    if command == group_switch::COMMAND_NEXT {
        state.group_switch_next.set(true);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        return Ok(true);
    }
    Ok(false)
}
