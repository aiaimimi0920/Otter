//! Actual message entry point for mainline extension shortcuts; focused input controls retain text editing, and cross-window state stores UnitId rather than HWND.
use super::*;
use crate::desktop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
unsafe fn editable(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return false;
    }
    let mut name = [0u16; 64];
    let n = GetClassNameW(hwnd, &mut name).max(0) as usize;
    let name = &name[..n];
    [w!("Edit"), w!("ComboBox"), w!("ComboLBox")]
        .iter()
        .any(|class| class.as_wide() == name)
}
unsafe fn document_for<'a>(
    documents: &'a [DocumentWindow],
    chrome: &super::chrome::Owner,
    hwnd: HWND,
) -> Option<&'a DocumentWindow> {
    if hwnd.is_invalid() {
        return None;
    }
    let root = GetAncestor(hwnd, GA_ROOTOWNER);
    let strip_host = chrome.strip_host(hwnd, root);
    documents.iter().find(|d| {
        d.is_alive()
            && (d.window.0 == hwnd
                || d.window.0 == root
                || Some(d.window.0) == strip_host
                || desktop::pin_window::preview::handle(&d.state) == Some(hwnd)
                || desktop::pin_window::preview::handle(&d.state) == Some(root)
                || d.panel.0 == hwnd
                || IsChild(d.panel.0, hwnd).as_bool()
                || d.parameters.as_ref().is_some_and(|panel| {
                    panel.handle() == hwnd || IsChild(panel.handle(), hwnd).as_bool()
                }))
    })
}
unsafe fn modifiers() -> u32 {
    u32::from(GetKeyState(VK_MENU.0 as i32) < 0)
        | (u32::from(GetKeyState(VK_CONTROL.0 as i32) < 0) << 1)
        | (u32::from(GetKeyState(VK_SHIFT.0 as i32) < 0) << 2)
        | (u32::from(GetKeyState(VK_LWIN.0 as i32) < 0 || GetKeyState(VK_RWIN.0 as i32) < 0) << 3)
}
fn enters_overlay_selection(command: &str) -> bool {
    matches!(
        command,
        desktop::extension_command_route::OCR
            | desktop::extension_command_route::OCR_OVERLAY
            | desktop::extension_command_route::TRANSLATE
            | desktop::extension_command_route::TRANSLATION_OVERLAY
            | "neuro.official/text-translation.toggle"
    )
}
impl Application {
    pub(super) unsafe fn sync_extension_shortcuts(&mut self) {
        let catalog = self.extensions.view.borrow().snapshot.clone();
        if let Err(error) = self.extension_shortcuts.sync(catalog) {
            eprintln!("native-extension-shortcuts: {error}");
        }
    }
    pub(super) unsafe fn translate_extension_shortcuts(&mut self, message: &MSG) -> bool {
        let global = message.message == WM_HOTKEY && message.hwnd.is_invalid();
        let mut local_ocr = None;
        let (definition, local_document) = if global {
            (
                self.extension_shortcuts
                    .global(message.wParam, message.lParam),
                None,
            )
        } else if matches!(message.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
            let key = message.wParam.0 as u32;
            let definition = self.extension_shortcuts.local(key, || modifiers());
            if definition.is_none() && key != u32::from(b'4') {
                return false;
            };
            let Some(document) = document_for(&self.documents, &self.chrome, message.hwnd) else {
                return false;
            };
            if editable(message.hwnd) {
                return false;
            }
            // Built-in pin shortcuts must not start a plugin session just because Loom is online.
            if key == u32::from(b'4') && desktop::display_snapshot::static_pin(&document.state) {
                local_ocr = match modifiers() {
                    1 => Some(true),
                    2 => Some(false),
                    _ => None,
                };
            }
            (definition, Some(document))
        } else {
            return false;
        };
        if definition.is_none() && local_ocr.is_none() {
            return false;
        }
        if !global && message.lParam.0 & (1 << 30) != 0 {
            return true;
        }
        if self.session_end.paused() || self.modals.blocked() || self.capture_active.get() {
            return global;
        }
        let document = if global {
            let target = self.extension_shortcuts.target.borrow();
            self.documents
                .iter()
                .find(|d| d.is_alive() && Some(&d.state.unit_id) == target.as_ref())
        } else {
            local_document
        };
        let Some(document) = document else {
            return global;
        };
        let state = &document.state;
        if !IsWindowEnabled(document.window.0).as_bool()
            || state.group_hidden.get()
            || !desktop::tool_panel_availability::Availability::capture(state)
                .is_some_and(|a| a.extension_allowed())
            || global
                && document_for(&self.documents, &self.chrome, GetForegroundWindow()).is_some()
                && editable(GetFocus())
        {
            return global;
        }
        if let Some(overlay) = local_ocr {
            let hwnd = document.window.0;
            *self.extension_shortcuts.target.borrow_mut() = Some(state.unit_id.clone());
            if !desktop::display_snapshot::static_pin_ready(state)
                || desktop::extension_commands::busy(state)
            {
                return true;
            }
            if overlay {
                if let Err(error) = desktop::edit_mode::execute(hwnd, state, true) {
                    eprintln!("native-ocr-shortcut-mode: {error}");
                } else {
                    desktop::local_ocr_job::toggle_overlay(hwnd, state);
                }
            } else {
                desktop::local_ocr_job::start_copy(hwnd, state);
            }
            return true;
        }
        let Some(definition) = definition.cloned() else {
            return false;
        };
        let Some(catalog) = &self.extension_shortcuts.catalog else {
            return global;
        };
        if !state
            .extensions
            .borrow()
            .snapshot
            .as_ref()
            .is_some_and(|s| std::sync::Arc::ptr_eq(s, catalog))
            || !desktop::extension_command_route::Context::capture(state)
                .with(|c| catalog.shortcut_available(&definition.id, c))
        {
            return global;
        }
        *self.extension_shortcuts.target.borrow_mut() = Some(state.unit_id.clone());
        if enters_overlay_selection(&definition.command)
            && IsWindowVisible(state.tool_panel.get()).as_bool()
            && state.canvas.borrow().editor.draft().is_none()
        {
            if let Err(error) = desktop::edit_mode::execute(document.window.0, state, true) {
                eprintln!("native-extension-shortcut-mode: {error}");
            }
        }
        if let Err(error) = desktop::extension_commands::request_command(
            document.window.0,
            state,
            &definition.command,
        ) {
            eprintln!("native-extension-shortcut-command: {error}");
        }
        true
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "application_extension_shortcut_tests.rs"]
mod tests;
