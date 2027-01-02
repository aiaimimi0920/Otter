//! Sole application initialization entry point; build owners from the first window's shared state while preserving field destruction order.
use super::*;
use crate::desktop::{loom_execution_tasks, loom_input_tasks};

impl Application {
    pub fn new(instance: HINSTANCE, mut initial: DocumentWindow) -> Self {
        otter_relay_ui::install_trigger_dialogs(otter_relay_ui::TriggerDialogs {
            show_trigger: super::super::shape_dialog::show_trigger,
            show_local_trigger: super::super::shape_dialog::show_local_trigger,
        });
        unsafe fn copy_region_hook(
            owner: windows::Win32::Foundation::HWND,
            image: &otter_media::image_decode_core::Image,
            rect: windows::Win32::Foundation::RECT,
            origin: windows::Win32::Foundation::POINT,
        ) -> windows::core::Result<()> {
            super::super::clipboard::copy_region(owner, image, rect, origin, None)
        }
        struct RecordingBoard(super::super::overlay_board_window::OverlayWindowSession);
        impl otter_record_ui::BoardSession for RecordingBoard {
            fn canvas_hwnd(&self) -> windows::Win32::Foundation::HWND {
                self.0.canvas_hwnd()
            }
            fn is_closed(&self) -> bool {
                self.0.is_closed()
            }
            unsafe fn set_bounds(&self, next: windows::Win32::Foundation::RECT) {
                self.0.set_bounds(next)
            }
        }
        unsafe fn spawn_board_hook(
            owner: windows::Win32::Foundation::HWND,
            bounds: windows::Win32::Foundation::RECT,
            show_save_pin: bool,
            recording: bool,
            whiteboard: bool,
        ) -> windows::core::Result<Box<dyn otter_record_ui::BoardSession>> {
            Ok(Box::new(RecordingBoard(
                super::super::overlay_board_window::OverlayWindowSession::spawn(
                    owner,
                    bounds,
                    show_save_pin,
                    recording,
                    whiteboard,
                )?,
            )))
        }
        otter_capture_ui::install_copy_region(copy_region_hook);
        otter_record_ui::install_hooks(otter_record_ui::RecordHooks {
            spawn_board: spawn_board_hook,
            open_recording: super::super::pin_anim_extract::open_recording,
            toast_position: super::super::quick_access_dock::toast_position,
        });
        let hotkey_enabled = initial.state.hotkey_enabled.clone();
        let shortcut_policy = initial.state.shortcut_policy.clone();
        let shortcut_display = initial.state.shortcut_display.clone();
        let tray_recovery = initial.state.tray.recovery.clone();
        let clear_pins = initial.state.tray.clear_pins.clone();
        let long_hotkey_enabled = initial.state.long_hotkey_enabled.clone();
        let live_hotkey_enabled = initial.state.live_hotkey_enabled.clone();
        let exit_requested = initial.state.exit_requested.clone();
        let session_end = initial.state.session_end.clone();
        let modals = initial.state.modals.clone();
        modals.register(&initial.state.file_dialog);
        let capture_active = initial.state.capture_active.clone();
        let capture_windows = initial.state.capture_windows.clone();
        let workspace_autosave = initial.state.workspace_autosave.clone();
        let interaction_extras = initial.state.interaction_extras.clone();
        let quick_access_prefs = initial.state.quick_access_prefs.clone();
        let auto_zoom_prefs = initial.state.auto_zoom_prefs.clone();
        let record_studio = initial.state.record_studio.clone();
        let long_recorder = initial.state.long_recorder.clone();
        let long_capture_prefs = initial.state.long_capture_prefs.clone();
        let delay_capture_prefs = initial.state.delay_capture_prefs.clone();
        let vault_export_prefs = initial.state.vault_export_prefs.clone();
        let ai_vision_prefs = initial.state.ai_vision_prefs.clone();
        let wave3_prefs_update_requested = initial.state.wave3_prefs_update_requested.clone();
        let group_switch_next = initial.state.group_switch_next.clone();
        let group_show_all = initial.state.group_show_all.clone();
        *capture_windows.borrow_mut() = initial.capture_handles().collect();
        let execution_wake = wake::Wake::new();
        initial
            .state
            .pin_print_worker
            .bind_notify(execution_wake.callback());
        initial
            .state
            .loom_mcp_worker
            .bind_notify(execution_wake.callback());
        initial
            .state
            .pin_ai_spatial
            .borrow_mut()
            .worker
            .bind_notify(execution_wake.callback());
        let execution_jobs = loom_execution_tasks::Tasks::with_notify(execution_wake.callback());
        let extensions = super::super::extension_catalog::Owner::new(
            initial.state.extensions.clone(),
            execution_wake.callback(),
        );
        let session = save_context::fresh(initial.state.unit_id.clone());
        let retired_edits =
            edit_retirement::Retired::with_archive(initial.state.image_archive.clone());
        let extension_commands = super::super::extension_commands::Owner::new(
            initial.state.extension_commands.clone(),
            execution_wake.callback(),
        );
        let chrome = super::chrome::Owner::default();
        *initial.state.chrome.borrow_mut() = chrome.bind();
        let pin_layout = pin_arrange::Owner::default();
        initial.state.shake.signals = pin_layout.signals.clone();
        initial.state.click.signals = pin_layout.click.clone();
        {
            let mut frozen = initial.state.frozen_library.borrow_mut();
            frozen.source = Some(session.original.clone());
            frozen.workers.notify = Some(execution_wake.callback());
        }
        Self {
            chrome,
            pin_layout,
            spatial_ai_picker: None,
            detached_layers: Vec::new(),
            source_links: Default::default(),
            edit_palette: initial.state.edit_palette.clone(),
            capture_history: history::worker::Owner::new(
                initial.state.capture_history.clone(),
                execution_wake.callback(),
            ),
            history_window: None,
            preferences_window: None,
            switch_hidden_ungrouped: Vec::new(),
            active_group_filter: Vec::new(),
            authorization_owner: Default::default(),
            local_loom: Default::default(),
            loom_compute: Default::default(),
            authorization: initial.state.authorization.clone(),
            live_sessions: Vec::new(),
            live_freeze_job: None,
            remote_sessions: Default::default(),
            surface_windows: Default::default(),
            #[cfg(test)]
            surface_journal_root: None,
            live_visibility: Default::default(),
            display_cache: Default::default(),
            display_composition: Default::default(),
            parameter_file_job: None,
            naming_import_job: None,
            naming_save_job: None,
            locale: locale::Owner::with_local(initial.state.display_language_request.clone()),
            locale_remote: Default::default(),
            shortcut_remote: Default::default(),
            pin_interaction_remote: Default::default(),
            appearance: initial.state.appearance.clone(),
            pin_interaction: initial.state.pin_interaction.clone(),
            watermark_remote: Default::default(),
            naming_document: Default::default(),
            art_issuers: Default::default(),
            naming_source: None,
            naming_profile_target: None,
            naming_autosave: initial.state.naming_autosave.clone(),
            ruler_options: initial.state.ruler_options.clone(),
            opacity_floor_locked: initial.state.opacity_floor_locked.clone(),
            ruler_update_requested: initial.state.ruler_update_requested.clone(),
            naming_autosave_request: false,
            catalog: initial.state.catalog.clone(),
            group_catalog: initial.state.group_catalog.clone(),
            group_meta: initial.state.group_meta.clone(),
            workspace: crate::workspace::Workspace::with_initial(initial.state.unit_id.clone()),
            executions: crate::graph_requests::Requests::default(),
            execution_jobs,
            shader_installation: None,
            shader_cache: Default::default(),
            input_jobs: loom_input_tasks::Tasks::new(execution_wake.callback()),
            local_arts: super::super::art_local_owner::Owner::new(execution_wake.callback()),
            execution_wake,
            extensions,
            extension_commands,
            extension_shortcuts: super::super::extension_shortcuts::Owner::new(
                initial.state.extension_target.clone(),
            ),
            naming: initial.state.naming.clone(),
            cache_policy: initial.state.cache_policy.clone(),
            copy_authority: initial.state.copy_authority.clone(),
            editable_clipboard: initial.state.editable_clipboard.clone(),
            frozen_library: initial.state.frozen_library.clone(),
            documents: vec![initial],
            restored_session: Some(session),
            retired_workflow: None,
            retired_edits,
            restore_job: None,
            save_job: None,
            save_origin: None,
            workspace_autosave,
            workspace_autosave_pending: None,
            workspace_checkpoint: None,
            projection_profile: Default::default(),
            projection_receive: Default::default(),
            projection_cleanup: Default::default(),
            projection_sender: Default::default(),
            account_projection: Default::default(),
            projection_edit: Default::default(),
            recycle_maintenance_pending: false,
            storage_cleanup: None,
            recycle_policy: Default::default(),
            runtime_prefs: Default::default(),
            interaction_extras,
            quick_access_prefs,
            auto_zoom_prefs,
            record_studio,
            long_recorder,
            long_capture_prefs,
            delay_capture_prefs,
            vault_export_prefs,
            ai_vision_prefs,
            wave3_prefs_update_requested,
            group_switch_next,
            group_show_all,
            saved_state: None,
            exit_after_save: false,
            exit_saved: None,
            open_after_save: None,
            instance,
            error: None,
            hotkey_enabled,
            shortcut_policy,
            shortcut_display,
            tray_recovery,
            clear_pins,
            long_hotkey_enabled,
            live_hotkey_enabled,
            capture_active,
            capture_windows,
            modals,
            exit_requested,
            exit_committed: false,
            staged_update: None,
            cli_ipc: None,
            session_end,
        }
    }
}
