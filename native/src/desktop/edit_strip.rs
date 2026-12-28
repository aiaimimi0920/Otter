//! Attached edit strips for pins: Neuro-mini draws baseline grouped layouts; Otter retains commands and host tracking.
use super::{Availability, State, Window};
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
use windows::core::Error;
use windows::{
    core::{Result, HSTRING},
    Win32::{Foundation::*, UI::WindowsAndMessaging::*},
};
#[path = "edit_strip_catalog.rs"]
pub(in crate::desktop) mod catalog;
#[path = "edit_strip_icons.rs"]
pub(in crate::desktop) mod icons;
#[path = "edit_strip_menus.rs"]
pub(in crate::desktop) mod menus;
#[path = "edit_strip_position.rs"]
pub(in crate::desktop) mod position;
#[cfg(test)]
use position::anchored;
pub(in crate::desktop) use position::moving_positions;
pub(super) use position::place;
#[cfg(test)]
#[path = "edit_strip_tests.rs"]
mod tests;
#[cfg(test)]
pub(in crate::desktop) fn icons_for_test(command: usize) -> neuro_mini_ui::Icon {
    icons::icon(command)
}
#[cfg(test)]
pub(super) fn control_ids() -> Vec<i32> {
    catalog::items()
        .iter()
        .filter_map(|item| match item {
            neuro_mini_ui::Item::Button(b) => Some(b.id as i32),
            _ => None,
        })
        .collect()
}
pub(super) unsafe fn detach_ime(panel: HWND) {
    use windows::Win32::UI::Input::Ime::{ImmAssociateContext, HIMC};
    let _ = ImmAssociateContext(panel, HIMC::default());
    for item in catalog::items() {
        let neuro_mini_ui::Item::Button(button) = item else {
            continue;
        };
        if let Ok(child) = GetDlgItem(Some(panel), i32::from(button.id)) {
            let mut class = [0u16; 16];
            if GetClassNameW(child, &mut class) == 6
                && String::from_utf16_lossy(&class[..6]).eq_ignore_ascii_case("button")
            {
                let _ = ImmAssociateContext(child, HIMC::default());
            }
        }
    }
}
pub(super) unsafe fn create(owner: HWND, state: &State, visible: bool) -> Result<Window> {
    let panel = Window(neuro_mini_ui::create(
        owner,
        crate::ui_text::text("edit-strip-title"),
        super::EXECUTE,
        &catalog::items(),
    )?);
    detach_ime(panel.0);
    crate::desktop::button_visual_scheme::attach_toolbar(panel.0)?;
    crate::desktop::pin_click_through::panels::bind(panel.0, owner, state, true)?;
    state.tool_panel.set(panel.0);
    place(owner, state, None)?;
    if visible {
        // Initially visible edit strips also enable selection by default; hidden creation preserves free pin dragging.
        {
            let mut canvas = state.canvas.borrow_mut();
            state.appearance.sync_to_canvas(&mut canvas);
            canvas.select_tool(crate::editor::Tool::Select);
        }
        super::prepare(panel.0, state)?;
        let _ = ShowWindow(panel.0, SW_SHOWNOACTIVATE);
    }
    Ok(panel)
}

/// Pins lack the old grid's scroll/property controls; use real edit-strip BUTTONs to verify selection-command delivery.
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
pub(in crate::desktop) unsafe fn smoke(owner: HWND, state: &State) -> Result<()> {
    use crate::editor::Tool;
    let panel = state.tool_panel.get();
    super::prepare(panel, state)?;
    let button = GetDlgItem(Some(panel), i32::from(catalog::MODE))?;
    for enabled in [true, false] {
        let _ = SendMessageW(button, BM_CLICK, None, None);
        let mut message = MSG::default();
        if !PeekMessageW(
            &mut message,
            Some(owner),
            super::EXECUTE,
            super::EXECUTE,
            PM_REMOVE,
        )
        .as_bool()
            || message.wParam.0 != usize::from(catalog::MODE)
        {
            return Err(Error::new(E_FAIL, "Pinned edit strip did not route click"));
        }
        DispatchMessageW(&message);
        let canvas = state.canvas.borrow();
        if canvas.tool != Tool::Select || canvas.selection_enabled != enabled {
            return Err(Error::new(
                E_FAIL,
                "Pinned edit strip did not toggle selection",
            ));
        }
    }
    super::super::edit_mode::toolbar_mode(owner, state, false)?;
    println!("native-edit-strip-smoke: button=true selection=true silent=true");
    Ok(())
}

fn key(id: u16) -> HSTRING {
    HSTRING::from(format!("Otter.EditStrip.Choice.{id}"))
}
unsafe fn choice(panel: HWND, id: u16) -> usize {
    if id == catalog::MODE {
        return 0x53;
    }
    let stored = GetPropW(panel, &key(id)).0 as usize;
    let values = catalog::choices(id);
    if values.contains(&stored) {
        stored
    } else {
        values.first().copied().unwrap_or(id as usize)
    }
}
fn allowed(state: &State, available: Availability, command: usize) -> bool {
    if command == crate::desktop::tool_commands::AUTO_REDACT_SENSITIVE {
        return available.allows(0x53) && crate::desktop::sensitive_review::eligible(state);
    }
    if command == catalog::RULER as usize {
        let c = state.canvas.borrow();
        return available.allows(0x53)
            && c.pinned
            && !c.live_pin
            && c.minified.is_none()
            && !state.pin_locked.get();
    }
    if command == catalog::OCR as usize {
        return available.allows(0x53)
            && available.allows(super::super::context_menu::COLOR)
            && if super::super::display_snapshot::static_pin(state) {
                !super::super::extension_commands::busy(state)
                    && super::super::display_snapshot::static_pin_ready(state)
            } else {
                super::super::extension_overlay::available(state, false)
            };
    }
    if command == catalog::TRANSLATE as usize {
        return available.allows(0x53)
            && available.allows(super::super::context_menu::COLOR)
            && super::super::extension_overlay::available(state, true);
    }
    if matches!(
        command,
        0x1007
            | 0x1008
            | crate::desktop::crop_input::START
            | crate::desktop::crop_input::STRIP_CUT
            | crate::desktop::crop_input::STRIP_INSERT
    ) {
        if !available.allows(0x53) || !available.allows(super::super::context_menu::COLOR) {
            return false;
        }
        let canvas = state.canvas.borrow();
        match command {
            0x1007 => canvas.editor.history_state().0,
            0x1008 => canvas.editor.history_state().1,
            _ => true,
        }
    } else {
        available.allows(command)
    }
}
pub(super) unsafe fn refresh(state: &State) {
    let panel = state.tool_panel.get();
    if !neuro_mini_ui::ready(panel) || super::popup::active(state) {
        return;
    }
    super::super::pin_settings::refresh(state);
    let Some(available) = Availability::capture(state) else {
        return;
    };
    let available = available.presentation();
    let Ok(canvas) = state.canvas.try_borrow() else {
        return;
    };
    let tool = canvas.tool;
    let line_faces = icons::LineFaces::read(&canvas);
    let solid_redact = canvas.tool_profiles.solid_redact;
    let callout = canvas.tool_profiles.callout;
    let selection_enabled = canvas.selection_enabled;
    let measuring = canvas.ruler.enabled;
    let crop = canvas.crop_mode;
    let crop_cmd = crate::desktop::crop_input::command_for_mode(canvas.crop_strip.mode);
    drop(canvas);
    let peer_command = if tool == crate::editor::Tool::Mosaic && solid_redact {
        Some(super::super::tool_commands::SOLID_REDACT)
    } else if tool == crate::editor::Tool::Text && callout {
        Some(super::super::tool_commands::CALLOUT)
    } else if tool == crate::editor::Tool::MagicEraser {
        Some(super::super::tool_commands::MAGIC_ERASER)
    } else if tool == crate::editor::Tool::Simplify {
        Some(super::super::tool_commands::SIMPLIFY)
    } else {
        None
    };
    for item in catalog::items() {
        let neuro_mini_ui::Item::Button(button) = item else {
            continue;
        };
        let mut command = choice(panel, button.id);
        if button.id == catalog::CROP {
            command = crop_cmd;
            if GetPropW(panel, &key(button.id)).0 as usize != command {
                let _ = SetPropW(panel, &key(button.id), Some(HANDLE(command as *mut _)));
            }
        } else if let Some(peer) = peer_command.filter(|c| catalog::choices(button.id).contains(c))
        {
            command = peer;
            if GetPropW(panel, &key(button.id)).0 as usize != command {
                let _ = SetPropW(panel, &key(button.id), Some(HANDLE(command as *mut _)));
            }
        } else if peer_command.is_none() {
            if let Some(entry) = super::super::tool_commands::TOOLS.iter().find(|entry| {
                button.id != catalog::MODE
                    && (entry.tool == tool
                        || (entry.tool == crate::editor::Tool::SpotRect && tool.spotlight()))
                    && catalog::choices(button.id).contains(&entry.id)
            }) {
                command = entry.id;
                if GetPropW(panel, &key(button.id)).0 as usize != command {
                    let _ = SetPropW(panel, &key(button.id), Some(HANDLE(command as *mut _)));
                }
            }
        }
        let active = (matches!(button.id, catalog::OCR | catalog::TRANSLATE)
            && state
                .canvas
                .borrow()
                .extension_views
                .as_ref()
                .is_some_and(|v| {
                    v.active(
                        &state.canvas.borrow(),
                        state.resolved_display.borrow().as_ref(),
                        button.id == catalog::TRANSLATE,
                    )
                }))
            || (button.id == catalog::SETTINGS && super::super::pin_settings::is_open(state))
            || !crop
                && if button.id == catalog::MODE {
                    !measuring && tool == crate::editor::Tool::Select && selection_enabled
                } else if let Some(peer) = peer_command {
                    command == peer
                } else {
                    super::super::tool_commands::TOOLS.iter().any(|entry| {
                        entry.id == command
                            && (entry.tool == tool
                                || (entry.tool == crate::editor::Tool::SpotRect
                                    && tool.spotlight()))
                    })
                }
            || (button.id == catalog::CROP && crop)
            || (button.id == catalog::RULER && measuring);
        let enabled = if button.id == catalog::SETTINGS {
            available.allows(super::super::context_menu::OPEN)
        } else {
            allowed(state, available, command)
        };
        let label = if button.id == catalog::MODE {
            if tool == crate::editor::Tool::Select && !selection_enabled {
                crate::ui_text::text("edit-select-silent")
            } else {
                crate::ui_text::text("edit-select")
            }
        } else if button.id == catalog::CROP {
            menus::label(command)
        } else if command == super::super::tool_commands::SOLID_REDACT {
            crate::ui_text::text("tool-solid-redact")
        } else if command == super::super::tool_commands::MAGIC_ERASER {
            crate::ui_text::text("tool-magic-eraser")
        } else if command == super::super::tool_commands::SIMPLIFY {
            crate::ui_text::text("tool-simplify")
        } else if command == super::super::tool_commands::CALLOUT {
            crate::ui_text::text("tool-callout")
        } else {
            super::super::tool_commands::TOOLS
                .iter()
                .find(|entry| entry.id == command)
                .map_or(button.label, |entry| {
                    entry.label().split('\t').next().unwrap_or(entry.label())
                })
        };
        if let Err(error) = neuro_mini_ui::update(
            panel,
            button.id,
            line_faces.icon(command),
            active,
            enabled,
            if button.id == catalog::SETTINGS {
                enabled
            } else {
                catalog::choices(button.id)
                    .iter()
                    .any(|command| allowed(state, available, *command))
            },
            label,
        ) {
            eprintln!("native-edit-strip-refresh: {error}");
        }
    }
    state.tool_panel_tool.set(Some(tool));
    state
        .tool_panel_style
        .set(Some(state.canvas.borrow().editor.style()));
    super::super::edit_properties::refresh(state);
    if let Err(error) = super::super::edit_extension_toolbar::refresh(state) {
        eprintln!("native-extension-toolbar-refresh: {error}");
    }
    if let Some(owner) = neuro_mini_ui::owner(panel) {
        if let Err(error) = place(owner, state, None) {
            eprintln!("native-edit-strip-place: {error}");
        } else if IsWindowVisible(panel).as_bool() {
            super::super::pin_ai_spatial::follow(owner, state);
        }
    }
}
pub(super) unsafe fn close(owner: HWND, state: &State) {
    if state.lifetime.owns(owner)
        && !state.session_end.paused()
        && !state.group_locked.get()
        && !state.group_hidden.get()
        && super::super::capture_input::exclusive_available(state)
    {
        if let Err(error) = super::super::edit_mode::toolbar_mode(owner, state, false) {
            eprintln!("native-edit-strip-close: {error}");
            return;
        }
        let _ = ShowWindow(state.tool_panel.get(), SW_HIDE);
        super::super::pin_ai_spatial::follow(owner, state);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(owner));
    }
}
pub(super) unsafe fn execute(owner: HWND, state: &State, id: usize, dropdown: bool) {
    if super::super::edit_extension_toolbar::handles(id) {
        if let Err(error) = super::super::edit_extension_toolbar::execute(owner, state, id) {
            eprintln!("native-extension-toolbar-command: {error}");
        }
        refresh(state);
        return;
    }
    let panel = state.tool_panel.get();
    if !state.lifetime.owns(owner)
        || state.session_end.paused()
        || state.group_locked.get()
        || state.group_hidden.get()
        || !super::super::capture_input::exclusive_available(state)
    {
        return;
    }
    let Some(available) = Availability::capture(state) else {
        return;
    };
    let id = id as u16;
    if !(if id == catalog::SETTINGS {
        available.allows(super::super::context_menu::OPEN)
    } else {
        available.allows(0x53)
    }) {
        return;
    }
    if !catalog::items()
        .iter()
        .any(|item| matches!(item,neuro_mini_ui::Item::Button(button) if button.id==id))
    {
        return;
    }
    if id == catalog::SETTINGS {
        if let Err(error) = super::super::pin_settings::toggle(owner, state) {
            eprintln!("native-pin-settings-open: {error}");
        }
        refresh(state);
        return;
    }
    if id == catalog::RULER {
        if !dropdown && allowed(state, available, id as usize) {
            super::super::pixel_ruler_hud::command(owner, state, id as usize);
        }
        refresh(state);
        return;
    }
    if id == catalog::AUTO_REDACT {
        if !dropdown && allowed(state, available, id as usize) {
            if let Err(e) = crate::desktop::sensitive_review::auto_redact(owner, state) {
                eprintln!("native-auto-redact: {e}");
            }
        }
        refresh(state);
        return;
    }
    if id == catalog::MODE {
        // Do not consume old dropdown requests; primary buttons directly toggle selection admission without entering modal menus.
        if !dropdown {
            if let Err(error) = super::super::edit_mode::toggle(owner, state) {
                eprintln!("native-edit-selection-toggle: {error}");
            }
        }
        refresh(state);
        return;
    }
    let command = if dropdown {
        match super::popup::preserve(state, || menus::show(owner, state, id)) {
            Ok(command) => command,
            Err(error) => {
                eprintln!("native-edit-strip-menu: {error}");
                return;
            }
        }
    } else {
        choice(panel, id)
    };
    apply_choice(owner, state, panel, id, dropdown, command);
}
unsafe fn apply_choice(
    owner: HWND,
    state: &State,
    panel: HWND,
    id: u16,
    dropdown: bool,
    command: usize,
) {
    let Some(available) = Availability::capture(state) else {
        return;
    };
    if command == 0 || !allowed(state, available, command) {
        return;
    }
    if command == crate::desktop::tool_commands::AUTO_REDACT_SENSITIVE {
        if let Err(e) = crate::desktop::sensitive_review::auto_redact(owner, state) {
            eprintln!("native-auto-redact: {e}");
        }
        refresh(state);
        return;
    }
    if catalog::choices(id).contains(&command) {
        let _ = SetPropW(panel, &key(id), Some(HANDLE(command as *mut _)));
    }
    let result = if id == catalog::OCR {
        if !super::super::display_snapshot::static_pin(state) {
            super::super::edit_mode::execute(owner, state, true)
                .and_then(|()| super::super::extension_overlay::toggle(owner, state, false))
        } else {
            super::super::edit_mode::execute(owner, state, true).map(|()| {
                let _ = super::super::local_ocr_job::toggle_overlay(owner, state);
            })
        }
    } else if id == catalog::TRANSLATE {
        super::super::edit_mode::execute(owner, state, true)
            .and_then(|()| super::super::extension_overlay::toggle(owner, state, true))
    } else if dropdown && id == catalog::CROP {
        super::super::menu_transition::prepare(owner, state).map(|()| {
            super::super::crop_input::select_from_menu(owner, state, command);
        })
    } else {
        super::super::context_menu::execute(owner, state, command)
    };
    if let Err(error) = result {
        eprintln!("native-edit-strip-command: {error}");
    }
    refresh(state);
}
pub(in crate::desktop) unsafe fn follow(owner: HWND, state: &State, message: u32) {
    if !matches!(message, WM_WINDOWPOSCHANGED | WM_DPICHANGED) {
        return;
    }
    let panel = state.tool_panel.get();
    if neuro_mini_ui::is_toolbar(panel) && IsWindowVisible(panel).as_bool() {
        if let Err(error) = place(owner, state, None) {
            eprintln!("native-edit-strip-follow: {error}");
        }
    }
    super::super::pin_settings::follow(owner, state);
    super::super::pin_ai_spatial::follow(owner, state);
}
