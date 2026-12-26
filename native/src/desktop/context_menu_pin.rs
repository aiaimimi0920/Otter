//! The application supplies the ordered selection; toolbar-only actions stay out.
use super::*;
use crate::{desktop as d, ui_text::text as tr};
#[cfg(test)]
pub(super) unsafe fn build(state: &State) -> Result<Menu> {
    build_with(state, false, |_| Ok(()))
}
pub(super) unsafe fn build_with(
    state: &State,
    pair: bool,
    layout: impl FnOnce(HMENU) -> Result<()>,
) -> Result<Menu> {
    use d::{copy_job, export_job::art_file, pin_egress_shortcuts as out, reference_ui as refs};
    let m = Menu(CreatePopupMenu()?);
    let menu = m.0;
    let image = state.resolved_display.borrow().is_some() || state.canvas.borrow().image.is_some();
    let flags = if image {
        MF_STRING
    } else {
        MF_STRING | MF_GRAYED
    };
    label(menu, copy_job::COMMAND, tr("pin-context-copy"), flags)?;
    label(
        menu,
        copy_job::COMMAND_BEAUTIFIED,
        tr("pin-context-copy-beautified"),
        flags,
    )?;
    d::pin_export_zoom::append(menu, state)?;
    use d::ai_clipboard_handoff as ai;
    if ai::eligible(state) {
        label(menu, ai::COMMAND, tr("ai-path-copy"), MF_STRING)?;
    }
    if ai::bundle_eligible(state) {
        let key = if state.force_redaction() {
            "ai-bundle-private"
        } else {
            "ai-bundle-copy"
        };
        label(menu, ai::BUNDLE, tr(key), MF_STRING)?;
    }
    if out::eligible(state) {
        label(menu, out::PUSH, tr("pin-mcp-menu"), MF_STRING)?
    }
    label(menu, EXPORT, tr("pin-context-save"), flags)?;
    label(
        menu,
        d::vault_export::COMMAND,
        tr("pin-context-vault-export"),
        flags,
    )?;
    if art_file::available(state) {
        label(menu, art_file::COMMAND, tr("export-art-file"), MF_STRING)?
    }
    d::device_authorization_ui::sender::card::append(menu, state)?;
    AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
    d::application::art_menu::append(menu, state, pair)?;
    if d::pin_palette_source::can_start(state) {
        d::pin_palette_dock::append_menu(menu, state)?
    }
    if out::eligible(state) {
        label(menu, out::PRINT, tr("pin-print-menu"), MF_STRING)?
    }
    d::extension_structured_input::append(menu, state)?;
    d::pin_anim_extract::menu(menu, state)?;
    d::group_menu::catalog::append_pin_menu(menu, state)?;
    layout(menu)?;
    AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
    refs::append_menu(menu, state)?;
    label(
        menu,
        d::group_lock::pin::COMMAND,
        tr("pin-lock-position"),
        MF_STRING
            | if state.pin_locked.get() {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            },
    )?;
    AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
    refs::append_close(menu, state)?;
    Ok(m)
}
