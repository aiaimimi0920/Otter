//! Native check menus for node execution policies; policy changes only retire old configurations without automatically starting execution.
use super::State;
use crate::graph_execution_config::Config;
#[cfg(test)]
use windows::core::w;
use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DestroyMenu, DestroyWindow, GetMenuState, HMENU,
    MF_BYCOMMAND, MF_CHECKED, MF_ENABLED, MF_GRAYED, MF_STRING, MF_UNCHECKED, WINDOW_EX_STYLE,
    WINDOW_STYLE,
};
pub(super) const FIRST: usize = 0x1085;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "execution_settings_tests.rs"]
mod tests;
pub(super) fn handles(command: usize) -> bool {
    (FIRST..FIRST + 4).contains(&command)
}
#[cfg(test)]
fn flags(config: Config) -> [bool; 4] {
    [
        config.upstream_driven,
        config.param_driven,
        config.listen_upstream,
        config.notify_downstream,
    ]
}
pub(super) unsafe fn toggle(hwnd: HWND, state: &State, command: usize) -> Result<()> {
    if !handles(command) {
        return Ok(());
    }
    update(hwnd, state, |config| match command - FIRST {
        0 => config.upstream_driven = !config.upstream_driven,
        1 => config.param_driven = !config.param_driven,
        2 => config.listen_upstream = !config.listen_upstream,
        3 => config.notify_downstream = !config.notify_downstream,
        _ => unreachable!("validated execution setting"),
    })
}
pub(super) unsafe fn toggle_upstream(hwnd: HWND, state: &State) -> Result<()> {
    update(hwnd, state, |config| {
        let enabled = !config.accepts_upstream_notification();
        config.upstream_driven = enabled;
        config.listen_upstream = enabled;
    })
}
unsafe fn update(hwnd: HWND, state: &State, change: impl FnOnce(&mut Config)) -> Result<()> {
    if !IsWindow(Some(hwnd)).as_bool() || state.group_locked.get() {
        return Ok(());
    }
    let mut selected = state.selected_art.borrow_mut();
    let Some(selected) = selected.as_mut() else {
        return Ok(());
    };
    let mut config = selected.execution;
    change(&mut config);
    super::execution_cancel::request(hwnd, state)?;
    selected.execution = config;
    Ok(())
}

#[cfg(test)]
pub(super) unsafe fn append(menu: HMENU, state: &State) -> Result<()> {
    let selected = state.selected_art.borrow();
    let Some(selected) = selected.as_ref() else {
        return Ok(());
    };
    for (index, (label, checked)) in [
        w!("上游变化触发执行"),
        w!("参数变化触发执行"),
        w!("接收上游执行通知"),
        w!("完成后通知下游"),
    ]
    .into_iter()
    .zip(flags(selected.execution))
    .enumerate()
    {
        AppendMenuW(
            menu,
            MF_STRING
                | if checked { MF_CHECKED } else { MF_UNCHECKED }
                | if state.group_locked.get() {
                    MF_GRAYED
                } else {
                    MF_ENABLED
                },
            FIRST + index,
            label,
        )?;
    }
    Ok(())
}
