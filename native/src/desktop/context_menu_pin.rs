//! Pins retain baseline menus; editing/debug commands stay on toolbars/shortcuts rather than crowding context menus.
use super::*;
use crate::desktop::export_job::art_file;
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
    if art_file::available(state) {
        label(
            menu.0,
            art_file::COMMAND,
            crate::ui_text::text("export-art-file"),
            MF_STRING,
        )?;
    }
    super::super::reference_ui::append_menu(menu.0, state)?;
    super::super::pin_anim_extract::menu(menu.0, state)?;
    super::super::device_authorization_ui::sender::card::append(menu.0, state)?;
    if state.canvas.borrow().pinned {
        if super::super::pin_egress_shortcuts::eligible(state) {
            use super::super::application::pin_layer_actions::{AI, LAYERS};
            label(
                menu.0,
                LAYERS,
                crate::ui_text::text("pin-layers-title"),
                MF_STRING,
            )?;
            label(menu.0, AI, crate::ui_text::text("pin-ai-title"), MF_STRING)?;
        }
        if super::super::pin_egress_shortcuts::eligible(state) {
            use super::super::pin_egress_shortcuts::{PRINT, PUSH};
            for (id, key) in [(PRINT, "pin-print-menu"), (PUSH, "pin-mcp-menu")] {
                label(menu.0, id, crate::ui_text::text(key), MF_STRING)?;
            }
        }
        super::super::extension_structured_input::append(menu.0, state)?;
        super::super::pin_palette_dock::append_menu(menu.0, state)?;
        use super::super::ai_clipboard_handoff as handoff;
        if super::super::sensitive_review::eligible(state) {
            label(
                menu.0,
                handoff::REVIEW,
                crate::ui_text::text("ai-sensitive-review"),
                MF_STRING,
            )?;
        }
        if super::super::ai_clipboard_handoff::eligible(state) {
            label(
                menu.0,
                super::super::ai_clipboard_handoff::COMMAND,
                crate::ui_text::text("ai-path-copy"),
                MF_STRING,
            )?;
        }
        if handoff::bundle_eligible(state) {
            let key = if state.force_redaction() {
                "ai-bundle-private"
            } else {
                "ai-bundle-copy"
            };
            label(
                menu.0,
                handoff::BUNDLE,
                crate::ui_text::text(key),
                MF_STRING,
            )?;
        }
        // Enter the ruler from the toolbar or Alt+R. Its in-mode tolerance control
        // remains reachable without adding another permanent entry to the pin menu.
        if available && !state.pin_locked.get() && state.resolved_display.borrow().is_none() {
            let c = state.canvas.borrow();
            if !c.live_pin && c.ruler.enabled {
                label(
                    menu.0,
                    super::super::pixel_ruler_hud::TOLERANCE,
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
