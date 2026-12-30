//! Sole entry point for attaching new windows to shared application state; register modal lifetime before creating HWND.
use super::*;
impl Application {
    pub(super) unsafe fn add_window(&mut self, visible: bool) -> Result<()> {
        self.add_state(State::new(None, false)?, visible)
    }
    pub(super) unsafe fn add_empty_resident_state(&mut self, state: State) -> Result<()> {
        self.add_state(state, false)
    }
    pub(super) unsafe fn add_state(&mut self, state: State, visible: bool) -> Result<()> {
        if self.documents.len() >= crate::workspace::MAX_UNITS {
            return Err(Error::new(
                E_OUTOFMEMORY,
                "Native document window budget exhausted",
            ));
        }
        self.documents
            .try_reserve(1)
            .map_err(|_| Error::new(E_OUTOFMEMORY, "Cannot allocate document owner"))?;
        let document = self.prepare_window(state, visible)?;
        self.workspace
            .add_units([document.state.unit_id.clone()])
            .map_err(|error| {
                Error::new(E_FAIL, format!("Cannot register workspace unit: {error:?}"))
            })?;
        let hwnd = document.window.0;
        let panel = document.panel.0;
        self.documents.push(document);
        self.sync_capture_windows();
        if visible {
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            if !panel.is_invalid() {
                let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
            }
        }
        Ok(())
    }

    pub(super) fn sync_capture_windows(&self) {
        let mut windows = self.capture_windows.borrow_mut();
        windows.clear();
        windows.extend(
            self.chrome
                .handles()
                .into_iter()
                .filter(|hwnd| !hwnd.is_invalid()),
        );
        windows.extend(
            self.documents
                .iter()
                .flat_map(|document| {
                    [
                        document.window.0,
                        document.panel.0,
                        document.state.parameters_ui.window(),
                        unsafe { crate::desktop::pin_settings::window(&document.state) }
                            .unwrap_or_default(),
                    ]
                })
                .filter(|hwnd| !hwnd.is_invalid()),
        );
    }
    pub(super) unsafe fn prepare_window_at(
        &self,
        state: State,
        observe: bool,
        frame: crate::pin_geometry::PinRect,
    ) -> Result<DocumentWindow> {
        let document =
            DocumentWindow::create_at(self.instance, self.bind_window_state(state), frame)?;
        if observe {
            // Fallible preparation for visible publication must still precede transaction commit, including Live freeze.
            crate::desktop::tool_panel::prepare(document.panel.0, &document.state)?;
            document.observe_priority()?;
        }
        Ok(document)
    }
    pub(super) fn source_window(&self, id: &crate::workspace_id::UnitId) -> Option<HWND> {
        if !self.workspace.contains(id) {
            return None;
        }
        self.documents
            .iter()
            .find(|document| document.state.unit_id == *id && unsafe { document.is_alive() })
            .map(|document| document.window.0)
    }
    pub(super) fn apply_wave3_runtime_prefs(
        &self,
        prefs: &crate::app_settings_document::LocalRuntimePrefs,
    ) {
        self.quick_access_prefs.set(prefs.quick_access);
        crate::desktop::sop_capture_session::apply_prefs(prefs.step_capture);
        self.auto_zoom_prefs.set(prefs.auto_zoom);
        self.long_capture_prefs.set(prefs.long_capture);
        self.delay_capture_prefs.set(prefs.delay_capture);
        *self.vault_export_prefs.borrow_mut() = prefs.vault_export.clone();
        self.ai_vision_prefs.set(prefs.ai_vision);
        crate::desktop::quick_access_dock::apply_prefs(prefs.quick_access);
    }

    pub(super) fn bind_window_state(&self, mut state: State) -> State {
        *state.chrome.borrow_mut() = self.chrome.bind();
        state.shake.signals = self.pin_layout.signals.clone();
        state.click.signals = self.pin_layout.click.clone();
        state.capture_history = self.capture_history.view.clone();
        state.image_archive = self.retired_edits.archive().clone();
        state
            .pin_print_worker
            .bind_notify(self.execution_wake.callback());
        state
            .loom_mcp_worker
            .bind_notify(self.execution_wake.callback());
        state
            .pin_ai_spatial
            .borrow_mut()
            .worker
            .bind_notify(self.execution_wake.callback());
        state.edit_palette = self.edit_palette.clone();
        state.naming = self.naming.clone();
        state.cache_policy = self.cache_policy.clone();
        state.frozen_library = self.frozen_library.clone();
        state.copy_authority = self.copy_authority.clone();
        state.editable_clipboard = self.editable_clipboard.clone();
        state.naming_autosave = self.naming_autosave.clone();
        state.ruler_options = self.ruler_options.clone();
        state.opacity_floor_locked = self.opacity_floor_locked.clone();
        state.ruler_update_requested = self.ruler_update_requested.clone();
        state
            .canvas
            .borrow_mut()
            .ruler
            .list
            .apply_options(self.ruler_options.get());
        state.display_language_request = self.locale.local.clone();
        state.workspace_autosave = self.workspace_autosave.clone();
        state.catalog = self.catalog.clone();
        state.extensions = self.extensions.view.clone();
        state.extension_commands = self.extension_commands.view.clone();
        state.extension_target = self.extension_shortcuts.target.clone();
        state.authorization = self.authorization.clone();
        state.group_catalog = self.group_catalog.clone();
        state.group_meta = self.group_meta.clone();
        state.hotkey_enabled = self.hotkey_enabled.clone();
        state.shortcut_policy = self.shortcut_policy.clone();
        state.pin_interaction = self.pin_interaction.clone();
        state.interaction_extras = self.interaction_extras.clone();
        state.quick_access_prefs = self.quick_access_prefs.clone();
        state.auto_zoom_prefs = self.auto_zoom_prefs.clone();
        state.record_studio = self.record_studio.clone();
        state.long_recorder = self.long_recorder.clone();
        state.long_capture_prefs = self.long_capture_prefs.clone();
        state.delay_capture_prefs = self.delay_capture_prefs.clone();
        state.vault_export_prefs = self.vault_export_prefs.clone();
        state.ai_vision_prefs = self.ai_vision_prefs.clone();
        state.wave3_prefs_update_requested = self.wave3_prefs_update_requested.clone();
        state.group_switch_next = self.group_switch_next.clone();
        state.group_show_all = self.group_show_all.clone();
        state.appearance = self.appearance.clone();
        state
            .appearance
            .sync_to_canvas(&mut state.canvas.borrow_mut());
        state.shortcut_display = self.shortcut_display.clone();
        state.tray.recovery = self.tray_recovery.clone();
        state.tray.clear_pins = self.clear_pins.clone();
        state.long_hotkey_enabled = self.long_hotkey_enabled.clone();
        state.live_hotkey_enabled = self.live_hotkey_enabled.clone();
        state.exit_requested = self.exit_requested.clone();
        state.session_end = self.session_end.clone();
        state.capture_active = self.capture_active.clone();
        state.capture_windows = self.capture_windows.clone();
        state.modals = self.modals.clone();
        state.modals.register(&state.file_dialog);
        state
    }
    pub(super) unsafe fn prepare_empty_host_window(&self) -> Result<DocumentWindow> {
        let state = self.bind_window_state(State::new(None, false)?);
        DocumentWindow::create_empty_host(self.instance, state)
    }
    pub(super) unsafe fn prepare_window(
        &self,
        state: State,
        observe: bool,
    ) -> Result<DocumentWindow> {
        self.prepare_import_window(state, observe, true)
    }
    pub(super) unsafe fn prepare_import_window(
        &self,
        state: State,
        observe: bool,
        prepare_strip: bool,
    ) -> Result<DocumentWindow> {
        let state = self.bind_window_state(state);
        let document = DocumentWindow::create(self.instance, state, false)?;
        if observe {
            if prepare_strip && !document.panel.0.is_invalid() {
                crate::desktop::tool_panel::prepare(document.panel.0, &document.state)?;
            }
            document.observe_priority()?;
        }
        Ok(document)
    }

    #[cold]
    #[inline(never)]
    unsafe fn show_creation_error(
        &self,
        source: &crate::workspace_id::UnitId,
        key: &'static str,
        error: &windows::core::Error,
    ) {
        if let Some(source) = self.source_window(source) {
            crate::desktop::modal_message::show(
                Some(source),
                &HSTRING::from(crate::ui_text::format(
                    key,
                    &[("error", error.to_string().into())],
                )),
                w!("Otter"),
                MB_OK | MB_ICONWARNING,
            );
        }
    }

    #[inline(never)]
    pub(super) unsafe fn flush_pending_window_creations(&mut self, visible: bool) -> Result<()> {
        let requests: Vec<_> = self
            .documents
            .iter()
            .filter(|document| document.state.new_window.replace(false))
            .map(|document| document.state.unit_id.clone())
            .collect();
        for source in requests {
            if let Err(error) = self.add_window(visible) {
                if !visible {
                    return Err(error);
                }
                self.show_creation_error(&source, "action-new-window-failed", &error);
            }
        }
        let pins: Vec<_> = self
            .documents
            .iter()
            .filter_map(|document| {
                document
                    .state
                    .new_pin
                    .borrow_mut()
                    .take()
                    .map(|pin| (document.state.unit_id.clone(), pin))
            })
            .collect();
        for (source, pins) in pins {
            if let Err(error) = self.add_prepared(pins, visible) {
                if !visible {
                    return Err(error);
                }
                self.show_creation_error(&source, "action-new-pin-failed", &error);
            }
        }
        Ok(())
    }
}
