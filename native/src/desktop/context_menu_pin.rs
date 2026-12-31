//! The application supplies the ordered selection; toolbar-only actions stay out.
use super::*;
use crate::{desktop as d, ui_text::text as tr};
#[cfg(test)]
pub(super) unsafe fn build(state: &State) -> Result<Menu> {
    build_with(state, false, |_| Ok(()), |_| Ok(()))
}

unsafe fn attach(root: HMENU, sub: Menu, title: &str) -> Result<()> {
    match GetMenuItemCount(Some(sub.0)) {
        -1 => return Err(windows::core::Error::from_win32()),
        0 => return Ok(()),
        _ => label(root, sub.0 .0 as usize, title, MF_POPUP)?,
    }
    // Only a successful AppendMenuW transfers ownership to the parent.
    std::mem::forget(sub);
    Ok(())
}

fn binding(state: &State, action: &str, label: &str) -> String {
    let label = label.replace('&', "&&");
    match state.shortcut_policy.borrow().chord(action) {
        Some(chord) => format!("{label}\t{}", chord.label()),
        None => label,
    }
}

pub(super) unsafe fn build_with(
    state: &State,
    pair: bool,
    stitch: impl FnOnce(HMENU) -> Result<()>,
    layout: impl FnOnce(HMENU) -> Result<()>,
) -> Result<Menu> {
    use d::{copy_job, reference_ui as refs};
    let m = Menu(CreatePopupMenu()?);
    let menu = m.0;
    let image = state.resolved_display.borrow().is_some() || state.canvas.borrow().image.is_some();
    let flags = if image {
        MF_STRING
    } else {
        MF_STRING | MF_GRAYED
    };
    label(menu, copy_job::COMMAND, tr("pin-context-copy"), flags)?;
    let egress = d::pin_egress_shortcuts::eligible(state);
    attach(
        menu,
        more_copy(state, flags, egress)?,
        tr("pin-context-more-copy"),
    )?;
    label(menu, EXPORT, tr("pin-context-save"), flags)?;
    label(
        menu,
        d::application::SAVE_PNG_DEFAULT,
        tr("pin-save-plain"),
        flags,
    )?;
    if state.last_export.borrow().is_some() {
        label(menu, REVEAL_EXPORT, tr("pin-export-reveal"), MF_STRING)?;
    }
    attach(
        menu,
        more_save(state, flags, egress)?,
        tr("pin-context-more-save"),
    )?;
    d::device_authorization_ui::sender::card::append(menu, state)?;
    AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
    d::application::art_menu::append(menu, state, pair)?;
    if d::pin_palette_source::can_start(state) {
        d::pin_palette_dock::append_menu(menu, state)?
    }
    d::extension_structured_input::append(menu, state)?;
    d::pin_anim_extract::menu(menu, state)?;
    stitch(menu)?;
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
    d::group_menu::catalog::append_pin_menu(menu, state)?;
    layout(menu)?;
    AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
    refs::append_close(menu, state)?;
    Ok(m)
}

unsafe fn more_copy(state: &State, flags: MENU_ITEM_FLAGS, egress: bool) -> Result<Menu> {
    use d::{copy_job, pin_egress_shortcuts as out};
    let m = Menu(CreatePopupMenu()?);
    let menu = m.0;
    if d::display_snapshot::static_pin(state) && state.anim_pin.borrow().is_none() {
        label(
            menu,
            COPY_ALL_OCR_TEXT,
            &format!("{}\tCtrl+4", tr("pin-ocr-copy-all")),
            flags,
        )?;
        AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
    }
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
    if egress {
        label(
            menu,
            out::PUSH,
            &binding(state, "pin.copy-mcp", tr("pin-mcp-menu")),
            MF_STRING,
        )?
    }
    Ok(m)
}

unsafe fn more_save(state: &State, flags: MENU_ITEM_FLAGS, egress: bool) -> Result<Menu> {
    use d::{export_job::art_file, pin_egress_shortcuts as out};
    let m = Menu(CreatePopupMenu()?);
    let menu = m.0;
    label(
        menu,
        d::vault_export::COMMAND,
        &binding(state, "pin.export-vault", tr("pin-context-vault-export")),
        flags,
    )?;
    if egress {
        label(menu, out::PRINT, tr("pin-print-menu"), MF_STRING)?
    }
    if art_file::available(state) {
        label(menu, art_file::COMMAND, tr("export-art-file"), MF_STRING)?
    }
    Ok(m)
}
