//! Pins retain baseline menus; editing/debug commands stay on toolbars/shortcuts rather than crowding context menus.
use super::*;
pub(super) unsafe fn build(state: &State) -> Result<Menu> {
    let menu = Menu(CreatePopupMenu()?);
    let available =
        state.resolved_display.borrow().is_some() || state.canvas.borrow().image.is_some();
    label(
        menu.0,
        EXPORT,
        crate::ui_text::text("common-save"),
        MF_STRING | if available { MF_ENABLED } else { MF_GRAYED },
    )?;
    super::super::reference_ui::append_menu(menu.0, state)?;
    if state.canvas.borrow().pinned {
        label(
            menu.0,
            super::super::group_lock::pin::COMMAND,
            crate::ui_text::text("pin-lock-position"),
            MF_STRING
                | if state.pin_locked.get() {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
        )?;
    }
    Ok(menu)
}
