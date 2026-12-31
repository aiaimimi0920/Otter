//! Application message pump: preserve dispatch/save/admission order, with emergency observation before ordinary business work.
use super::*;
use crate::desktop;
#[path = "local_ocr_idle_driver.rs"]
mod local_ocr_idle_driver;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "export_capture_window_tests.rs"]
mod export_capture_window_tests;

impl Application {
    pub(in crate::desktop) unsafe fn run(
        mut self,
        startup: Option<desktop::SessionStartup>,
    ) -> Result<()> {
        let control = std::rc::Rc::clone(&self.session_end);
        desktop::session_end::with_owner(&control, || {
            // All main-loop errors go through shared cleanup first; neither ? nor a nonzero WM_QUIT may bypass the Live message pump.
            let result = self.run_loop(startup);
            self.collect_closed();
            self.shutdown();
            result?;
            self.error.take().map_or(Ok(()), Err)
        })
    }
    pub(super) unsafe fn run_loop(
        &mut self,
        startup: Option<desktop::SessionStartup>,
    ) -> Result<()> {
        let initial = &self.documents[0];
        if crate::elevation_status::allows_desktop_integrations() {
            desktop::extension_catalog::request(initial.window.0, &initial.state)?;
            self.enable_local_loom();
            self.locale_remote.enable();
            self.shortcut_remote.enabled = true;
            self.pin_interaction_remote.enabled = true;
            self.watermark_remote.enabled = true;
        } else {
            let mut view = self.authorization.borrow_mut();
            view.closed = true;
            view.status = crate::ui_text::text("loom-needs-standard-session").into();
        }
        let initial = &self.documents[0];
        self.hotkey_enabled.set(true);
        desktop::global_capture::install(initial.window.0, &initial.state);
        if self.cli_ipc.is_none() {
            match desktop::otter_cli_ipc::Server::start(self.execution_wake.callback()) {
                Ok(server) => self.cli_ipc = Some(server),
                Err(err) => eprintln!("native-cli-ipc-unavailable: {err}"),
            }
        }
        self.ensure_tray();
        for doc in &self.documents {
            doc.observe_priority()?;
            doc.show_content(SW_SHOWNOACTIVATE);
        }
        initial.show_content(SW_SHOWNORMAL);
        self.refresh_appearance_context();
        // Finish initial window activation/hotkey registration before freezing restore sources, or normal startup would invalidate its own credentials.
        if let Some(startup) = startup {
            self.request_restore_input(
                desktop::session_job::Input::File(startup.path),
                startup.root,
                startup.space,
            )?;
        }
        let mut message = MSG::default();
        let mut emergency = crate::emergency_exit::Tracker::default();
        let mut keep_hotkeys = self.hotkey_enabled.get();
        let mut tutorial_host = None;
        let mut indexing = local_ocr_idle_driver::Driver::default();
        loop {
            indexing.tick(self);
            if self.documents.iter().any(|doc| doc.is_alive()) {
                keep_hotkeys = self.hotkey_enabled.get();
            }
            let status = self.next_live_message(&mut message)?;
            if status == -1 {
                return Err(Error::from_win32());
            }
            if status == 0 {
                if message.wParam.0 != 0 {
                    return Err(Error::new(E_FAIL, "Native message callback failed"));
                }
                if !self.session_end.ended()
                    && !self.exit_committed
                    && (self.runtime_prefs.borrow().close_to_tray
                        || self.record_studio.occupied()
                        || self.long_recorder.occupied()
                        || desktop::sop_capture_session::occupied()
                        || desktop::sop_review_window::occupied())
                    && !self.documents.iter().any(|doc| doc.is_alive())
                {
                    self.resume_empty_workspace(keep_hotkeys)?;
                    if !self.runtime_prefs.borrow().close_to_tray
                        && (desktop::sop_capture_session::occupied()
                            || desktop::sop_review_window::occupied())
                    {
                        tutorial_host = self.documents.first().map(|d| d.state.unit_id.clone());
                    }
                    continue;
                }
                if self.session_end.ended() {
                    self.checkpoint_exiting(); // System shutdown is not user deletion of the last Unit; do not write an empty workspace.
                } else {
                    self.finish_deleted_workspace()?;
                }
                break;
            }
            // The emergency path bypasses save/modal/business freezes; the original parent-death recovery owner still restores Live sources.
            if crate::emergency_watchdog::observe_message(
                &mut emergency,
                message.message,
                message.wParam.0,
            ) {
                std::process::exit(0);
            }
            // Record the actual registrant; transfer only when it closes, without restarting hotkeys the user deliberately disabled.
            let hotkey_owner = self
                .documents
                .iter()
                .find(|document| desktop::shortcut_registry::owns(&document.state))
                .map(|document| document.window.0);
            if self.session_end.paused() {
                // Business hosts have a separate synchronous gate; do not forward posted input to standard child controls here either.
                if !desktop::session_end::blocks_input(message.message) {
                    DispatchMessageW(&message);
                }
                continue;
            }
            // Toolbars may retain focus elsewhere; finish in-place text editing before external clicks/saving change the document.
            if self.documents.iter().any(|document| {
                desktop::text_input::inline::before_message(
                    document.window.0,
                    &document.state,
                    &message,
                )
            }) {
                continue;
            }
            // First copy at most 4 owner-validated handles; keyboard translation may dispatch synchronously, so do not borrow the owner across it.
            self.dispatch_local_message(&message);
            // The initiating pin may have closed. Deliver only after the dialog callback unwinds.
            if self.record_studio.finished() {
                if let Some(doc) = self.documents.iter().find(|d| d.is_alive()) {
                    self.record_studio.settle(doc.window.0, &doc.state);
                }
            }
            if self.process_clear_pins() && self.documents.is_empty() {
                // The last host queued WM_QUIT. Let the normal empty-workspace path reinstall the resident.
                continue;
            }
            self.process_context_menu();
            self.process_layer_history();
            // Only retire the untouched hidden host created for this tutorial. A pin created
            // from review, or any newly opened workspace, has its own lifetime.
            if let Some(unit) = &tutorial_host {
                let untouched = matches!(self.documents.as_slice(), [d] if d.is_alive()
                    && &d.state.unit_id == unit && !IsWindowVisible(d.window.0).as_bool()
                    && d.state.canvas.borrow().image.is_none() && d.state.new_pin.borrow().is_none()
                    && d.state.open_job.borrow().is_none());
                if !untouched || self.runtime_prefs.borrow().close_to_tray {
                    tutorial_host = None;
                } else if !desktop::sop_capture_session::occupied()
                    && !desktop::sop_review_window::occupied()
                    && !self.record_studio.occupied()
                    && !self.long_recorder.occupied()
                {
                    tutorial_host = None;
                    self.exit_requested.set(true);
                }
            }
            if self.close_requested() {
                continue;
            }
            self.pending_groups(true)?;
            let transfer = hotkey_owner.is_some_and(|owner| {
                !self
                    .documents
                    .iter()
                    .any(|document| document.window.0 == owner && document.is_alive())
            });
            desktop::application_hotkey::process_with(
                &self.documents,
                |hwnd, state, enabled| desktop::global_capture::set(hwnd, state, enabled),
                |source, error| {
                    if IsWindow(Some(source)).as_bool() {
                        crate::desktop::modal_message::show(
                            Some(source),
                            &HSTRING::from(crate::ui_text::format1(
                                "action-hotkey-failed",
                                "error",
                                error.to_string(),
                            )),
                            w!("Otter"),
                            MB_OK | MB_ICONWARNING,
                        );
                    }
                },
            );
            self.pending_windows(true)?;
            // Flush ordinary screenshot delivery before trying to reuse its pin mailbox.
            if self.long_recorder.finished() {
                if let Some(doc) = self.documents.iter().find(|d| {
                    d.is_alive()
                        && desktop::capture_input::exclusive_available(&d.state)
                        && d.state.open_job.borrow().is_none()
                        && d.state.new_pin.borrow().is_none()
                }) {
                    self.long_recorder.settle(doc.window.0, &doc.state);
                    // An immediate Quick Access result also needs a polling turn.
                    self.execution_wake.callback()();
                }
            }
            let archive_error = self.retired_edits.archive().borrow_mut().error.take();
            if let Some(e) = archive_error {
                if let Some(d) = self.documents.iter().find(|d| d.is_alive()) {
                    self.save_message(
                        &d.state.unit_id,
                        &crate::ui_text::format1("archive-failed", "error", e),
                        true,
                    );
                }
            }
            self.pending_save_ui();
            self.pending_open_session();
            self.pending_naming_import();
            self.pending_naming_save();
            self.process_display_language();
            self.refresh_appearance_context();
            self.sync_frozen_menu();
            if transfer
                && !self
                    .documents
                    .iter()
                    .any(|document| desktop::shortcut_registry::owns(&document.state))
            {
                if let Some(document) = self.documents.first() {
                    desktop::global_capture::install(document.window.0, &document.state);
                }
            }
            self.ensure_tray();
        }
        Ok(())
    }

    pub(super) unsafe fn process_clear_pins(&mut self) -> bool {
        if !self.clear_pins.replace(false) {
            return false;
        }
        self.execute_clear_pins()
    }

    #[inline(never)]
    unsafe fn execute_clear_pins(&mut self) -> bool {
        self.cancel_live_freeze();
        for session in &mut self.live_sessions {
            session.stop();
        }
        self.remote_sessions.cancel_viewers();
        for doc in &self.documents {
            if doc.is_alive() && doc.state.canvas.borrow().pinned {
                // Hide the pin and its attached chrome together, but never veto closure on a hide failure.
                if let Err(error) = chrome::hide_pin(doc.window.0, &doc.state) {
                    eprintln!("native-clear-pins-hide: {error}");
                }
                if doc.is_alive() {
                    if let Err(error) = DestroyWindow(doc.window.0) {
                        eprintln!("native-clear-pins: {error}");
                    }
                }
            }
        }
        let previous = self.documents.len();
        self.collect_closed();
        if self.documents.len() == previous {
            // A standalone Live pin is not a DocumentWindow, so collect_closed may see no change.
            self.retain_workspace_owners();
        }
        true
    }

    pub(super) unsafe fn dispatch_local_message(&mut self, message: &MSG) {
        self.route_local_message(message);
        // Both keyboard translation and normal dispatch can finish an export.
        // Consume the draft only after Win32 returns, before processing exit.
        if self.modals.export_open() {
            for doc in &self.documents {
                desktop::export_job::settle_panel(doc.window.0, &doc.state);
            }
        }
    }

    unsafe fn route_local_message(&mut self, message: &MSG) {
        if self.modals.translate_export(message)
            || self.record_studio.translate(message)
            || desktop::sop_review_window::translate(message)
        {
            return;
        }
        if self.intercept_spatial_ai_picker(message) {
            return;
        }
        let confirmation_key = (WM_KEYFIRST..=WM_KEYLAST).contains(&message.message)
            && self
                .local_arts
                .confirmation_handles()
                .into_iter()
                .any(|hwnd| desktop::art_local_window::translate_confirmation(hwnd, message));
        let share = self.authorization.borrow().share.clone();
        let share_key = share
            .as_ref()
            .is_some_and(|window| window.translate(message));
        let ai_alt_e = (matches!(message.message, WM_SYSKEYDOWN | WM_KEYDOWN)
            && matches!(message.wParam.0 as u8, b'E' | b'e')
            && self
                .documents
                .iter()
                .any(|d| desktop::pin_ai_spatial::alt_e_key(&d.state, message)))
            || (message.message == WM_SYSCHAR
                && matches!(message.wParam.0 as u8, b'E' | b'e')
                && self
                    .documents
                    .iter()
                    .any(|d| desktop::pin_ai_spatial::owns_message_window(&d.state, message.hwnd)));
        if ai_alt_e {
            return;
        }
        if self
            .documents
            .iter()
            .any(|d| desktop::pin_ai_spatial::is_ai_text_input(&d.state, message.hwnd))
        {
            let _ = TranslateMessage(message);
            DispatchMessageW(message);
            return;
        }
        if !share_key
            && !self
                .documents
                .iter()
                .any(|d| desktop::pin_settings::translate_targets(&d.state, message))
            && !(matches!(message.message, WM_SYSKEYDOWN | WM_KEYDOWN)
                && message.wParam.0 == b'R' as usize
                && self
                    .documents
                    .iter()
                    .any(|d| desktop::tool_panel::ruler_key(&d.state, message)))
            && !self
                .documents
                .iter()
                .any(|d| desktop::edit_properties::presets::key(d.window.0, &d.state, message))
            && !self.translate_extension_shortcuts(message)
            && !self.translate_workspace_chrome(message)
            && !confirmation_key
            && !self
                .history_window
                .as_ref()
                .is_some_and(|window| window.translate(message))
            && !self
                .preferences_window
                .as_mut()
                .is_some_and(|window| window.translate(message))
            && !self.documents.iter().any(|document| {
                document
                    .parameters
                    .as_ref()
                    .is_some_and(|panel| panel.translate(message))
            })
            && !self.documents.iter().any(|document| {
                desktop::extension_notices::translate(&document.state, message)
                    || desktop::tool_panel::translate(&document.state, message)
            })
        {
            let _ = TranslateMessage(message);
            DispatchMessageW(message);
        }
    }

    unsafe fn ensure_tray(&self) {
        self.ensure_tray_with(|doc| desktop::tray::start(doc.window.0, &doc.state));
    }
    pub(super) unsafe fn ensure_tray_with(
        &self,
        install: impl FnOnce(&DocumentWindow) -> Result<()>,
    ) {
        if self
            .documents
            .iter()
            .any(|doc| doc.is_alive() && desktop::tray::is_resident(&doc.state))
        {
            return;
        }
        // The resident icon attaches to a live host; hand it to the new host after closure or full session replacement, rather than creating one per pin.
        if let Some(doc) = self.documents.iter().find(|doc| doc.is_alive()) {
            if let Err(error) = install(doc) {
                eprintln!("native-tray-start: {error}");
                desktop::tray::expose_empty_host(doc.window.0, &doc.state);
            }
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "application_tray_tests.rs"]
mod tray_tests;
