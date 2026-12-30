//! Delay and mode are chosen in the shared launcher, never in a second submenu.
use super::*;
use crate::desktop::capture_countdown as delay;
pub(super) unsafe fn append(menu: HMENU, state: &State) -> Result<()> {
    AppendMenuW(
        menu,
        MF_STRING
            | if delay::ready(state) && !delay::active() {
                MF_ENABLED
            } else {
                MF_GRAYED
            },
        delay::START,
        &windows::core::HSTRING::from(super::actions::tray_label(
            state,
            delay::START,
            crate::ui_text::text("tray-delay"),
        )),
    )
}
pub(super) unsafe fn execute(hwnd: HWND, state: &State, id: usize) -> Result<bool> {
    if id != delay::START {
        return Ok(false);
    }
    delay::start(hwnd, state, id)?;
    Ok(true)
}
