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
        super::super::extension_structured_input::append(menu.0, state)?;
        if super::super::ai_clipboard_handoff::eligible(state) {
            label(
                menu.0,
                super::super::ai_clipboard_handoff::COMMAND,
                crate::ui_text::text("ai-path-copy"),
                MF_STRING,
            )?;
        }
        if available
            && !state.pin_locked.get()
            && state.resolved_display.borrow().is_none()
            && !state.canvas.borrow().live_pin
        {
            use crate::desktop::pixel_ruler_hud::{TOGGLE, TOLERANCE};
            let c = state.canvas.borrow();
            label(
                menu.0,
                TOGGLE,
                crate::ui_text::text("pin-ruler-toggle"),
                MF_STRING
                    | if c.ruler.enabled {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    },
            )?;
            if c.ruler.enabled {
                label(
                    menu.0,
                    TOLERANCE,
                    &crate::ui_text::format(
                        "pin-ruler-tolerance",
                        &[("value", c.ruler.tolerance.into())],
                    ),
                    MF_STRING,
                )?;
            }
        }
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
