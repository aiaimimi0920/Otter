//! Tool-group options use original menu-target evidence/modal admission, without bypassing command availability or background-task ownership.
use super::*;
/// Read the effective chord, not the default suffix from the translation.
pub(super) fn tooltip(state: &State, command: usize, label: &str) -> String {
    let mut name = label.split('\t').next().unwrap_or(label);
    let key = match command {
        id if id == catalog::MODE as usize => Some("Q".into()),
        0x1007 => Some("Ctrl+Z".into()),
        0x1008 => Some("Ctrl+Y".into()),
        id if id == catalog::RULER as usize => {
            name = name.split(" · ").next().unwrap_or(name);
            Some("Alt+R".into())
        }
        id if id == catalog::OCR as usize => Some("Alt+4".into()),
        id if id == catalog::TRANSLATE as usize => Some("Alt+5".into()),
        _ => crate::desktop::tool_commands::TOOLS
            .iter()
            .find(|e| e.id == command)
            .and_then(|e| e.shortcut(state)),
    };
    match key {
        Some(key) => format!("{name} ({key})"),
        None => name.to_owned(),
    }
}
pub(super) unsafe fn show(owner: HWND, state: &State, id: u16) -> Result<usize> {
    show_group(owner, state, id)
}
unsafe fn show_group(owner: HWND, state: &State, id: u16) -> Result<usize> {
    let panel = state.tool_panel.get();
    let Some(available) = Availability::capture(state) else {
        return Ok(0);
    };
    let line_faces = icons::LineFaces::read(&state.canvas.borrow());
    let entries = catalog::choices(id)
        .iter()
        .map(|command| {
            let raw = label(*command);
            neuro_mini_ui::MenuItem {
                id: *command as u16,
                label: raw.split('\t').next().unwrap_or(raw).into(),
                shortcut: crate::desktop::tool_commands::TOOLS
                    .iter()
                    .find(|entry| entry.id == *command)
                    .and_then(|entry| entry.shortcut(state))
                    .unwrap_or_default(),
                icon: line_faces.icon(*command),
                selected: choice(panel, id) == *command,
                enabled: allowed(state, available, *command),
            }
        })
        .collect();
    let mut anchor = RECT::default();
    GetWindowRect(GetDlgItem(Some(panel), id as i32)?, &mut anchor)?;
    let target = crate::desktop::popup_menu::target::MenuTarget::capture(&state.canvas.borrow());
    let result = {
        let Some(_modal) = crate::desktop::file_dialog::Guard::begin(&state.file_dialog) else {
            return Ok(0);
        };
        let _popup = state.modals.enter_popup(&state.file_dialog);
        crate::desktop::strip_theme::track_menu(panel, anchor, entries, false)?
    };
    Ok(
        if state.lifetime.owns(owner)
            && state.tool_panel.get() == panel
            && target.matches(&state.canvas.borrow())
        {
            result.map_or(0, usize::from)
        } else {
            0
        },
    )
}
pub(in crate::desktop) fn label(command: usize) -> &'static str {
    match command {
        0x1022 => crate::ui_text::text("edit-rasterize-selection"),
        0x1023 => crate::ui_text::text("edit-rasterize-all"),
        crate::desktop::crop_input::START => crate::ui_text::text("crop-mode-rect"),
        crate::desktop::crop_input::STRIP_CUT => crate::ui_text::text("crop-mode-strip-cut"),
        crate::desktop::crop_input::STRIP_INSERT => crate::ui_text::text("crop-mode-strip-insert"),
        crate::desktop::tool_commands::SOLID_REDACT => crate::ui_text::text("tool-solid-redact"),
        crate::desktop::tool_commands::MAGIC_ERASER => crate::ui_text::text("tool-magic-eraser"),
        crate::desktop::tool_commands::SIMPLIFY => crate::ui_text::text("tool-simplify"),
        crate::desktop::tool_commands::CALLOUT => crate::ui_text::text("tool-callout"),
        _ => crate::desktop::tool_commands::TOOLS
            .iter()
            .find(|entry| entry.id == command)
            .map_or("", |entry| entry.label()),
    }
}
