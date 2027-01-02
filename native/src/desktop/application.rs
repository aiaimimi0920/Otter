//! Single-UI-thread document collection; execute creation requests after callbacks return to avoid reentrant window creation while borrowing the model.
use super::{document_window::DocumentWindow, foundation::*, State};
use crate::win_prelude::wm_app::*;
use windows::core::{w, Error, Result, HSTRING};

#[path = "application_chrome.rs"]
pub(super) mod chrome;

#[path = "application_account_owner.rs"]
mod account_owner;
#[path = "application_account_projection.rs"]
mod account_projection;
#[path = "application_add_art.rs"]
pub(super) mod add_art;
#[path = "application_art_menu.rs"]
pub(super) mod art_menu;
#[path = "application_authorization.rs"]
mod authorization;
#[path = "application_commands.rs"]
mod commands;
#[path = "application_context_menu.rs"]
mod context_menu;
#[path = "application_frozen_menu.rs"]
mod frozen_menu;
#[path = "application_loom_connection.rs"]
mod loom_connection;
#[path = "application_pin_arrange.rs"]
pub(in crate::desktop) mod pin_arrange;
#[path = "pin_layer_actions.rs"]
pub(super) mod pin_layer_actions;
pub(in crate::desktop) use pin_arrange::stitch::{Job as StitchJob, Source as ComposedPinSource};
#[path = "application_projection_inbox.rs"]
mod projection;
#[path = "application_projection_edit.rs"]
mod projection_edit;
#[path = "application_projection_sender.rs"]
mod projection_sender;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
pub(super) use commands::request;
pub(super) use commands::{
    execute, handles, request_exit, AUTO_NAMING, EXIT_APPLICATION, IMPORT_NAMING, NEW_WINDOW,
    OPEN_SESSION, OPEN_SESSION_ASSETS, SAVE_NAMING, SAVE_PNG_DEFAULT, SAVE_SESSION,
    SAVE_SESSION_AS, UPDATE_NAMING,
};
#[path = "application_appearance_settings.rs"]
pub(super) mod appearance;
#[path = "application_art_issuer_confirmation.rs"]
mod art_issuer_confirmation;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "application_chain_tests.rs"]
mod chain_tests;
#[path = "application_display.rs"]
mod display;
#[path = "application_display_composition.rs"]
mod display_composition;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_drop_smoke.rs"]
mod drop_smoke;
#[path = "application_edit_palette.rs"]
mod edit_palette;
#[path = "application_edit_retirement.rs"]
mod edit_retirement;
#[path = "application_execution.rs"]
mod execution;
#[path = "application_execution_start.rs"]
mod execution_start;
#[cfg(test)]
#[path = "application_execution_test_peer.rs"]
mod execution_test_peer;
#[cfg(test)]
#[path = "application_execution_test_pump.rs"]
mod execution_test_pump;
#[path = "application_exit.rs"]
mod exit;
#[path = "application_exit_intent.rs"]
mod exit_intent;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_exit_save_smoke.rs"]
mod exit_save_smoke;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "application_extension_catalog_tests.rs"]
mod extension_catalog_tests;
#[path = "application_extension_shortcuts.rs"]
mod extension_shortcuts;
#[path = "application_extension_views.rs"]
mod extension_views;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_group_lock_smoke.rs"]
mod group_lock_smoke;
#[path = "application_group_switch.rs"]
pub(super) mod group_switch;
#[path = "application_group_visibility.rs"]
mod group_visibility;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_group_visibility_smoke.rs"]
mod group_visibility_smoke;
#[path = "application_groups.rs"]
mod groups;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_groups_smoke.rs"]
mod groups_smoke;
#[path = "application_capture_history.rs"]
pub(super) mod history;
#[path = "application_image_inputs.rs"]
mod image_inputs;
#[path = "application_import.rs"]
mod import;
#[path = "application_initialize.rs"]
mod initialize;
#[path = "application_input_preparation.rs"]
mod input_preparation;
#[path = "application_links.rs"]
mod links;
#[path = "application_live.rs"]
mod live;
#[path = "application_live_viewer.rs"]
mod live_viewer;
#[path = "application_local_art.rs"]
mod local_art;
#[path = "application_local_art_node.rs"]
mod local_art_node;
#[path = "application_locale.rs"]
pub(super) mod locale;
#[path = "application_locale_remote.rs"]
mod locale_remote;
#[path = "application_loop.rs"]
mod message_loop;
#[path = "application_naming_autosave.rs"]
mod naming_autosave;
#[path = "application_naming_import.rs"]
mod naming_import;
#[path = "application_naming_save.rs"]
mod naming_save;
#[path = "application_open_session.rs"]
mod open_session;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_open_smoke.rs"]
mod open_smoke;
#[path = "application_parameter_files.rs"]
mod parameter_files;
#[path = "application_parameter_panel.rs"]
mod parameter_panel;
#[path = "application_parameter_views.rs"]
mod parameter_views;
#[path = "application_parameters.rs"]
mod parameters;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_paste_smoke.rs"]
mod paste_smoke;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "application_pin_interaction_joint.rs"]
mod pin_interaction_joint;
#[path = "application_pin_interaction_remote.rs"]
mod pin_interaction_remote;
#[path = "application_pin_interaction_save.rs"]
mod pin_interaction_save;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_pin_smoke.rs"]
mod pin_smoke;
#[path = "application_propagation.rs"]
mod propagation;
#[path = "application_remote_live.rs"]
mod remote_live;
#[path = "application_resident.rs"]
mod resident;
#[path = "application_restore_batch.rs"]
pub mod restore_batch;
#[path = "application_restore_rebind.rs"]
mod restore_rebind;
#[path = "application_restore_window.rs"]
mod restore_window;
#[path = "application_save_context.rs"]
mod save_context;
#[path = "application_save_control.rs"]
mod save_control;
#[path = "application_save_disk.rs"]
mod save_disk;
#[path = "application_save_publish.rs"]
mod save_publish;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_save_replace_smoke.rs"]
mod save_replace_smoke;
#[path = "application_save_snapshot.rs"]
pub mod save_snapshot;
#[path = "application_save_state.rs"]
mod save_state;
#[path = "application_save_ui.rs"]
mod save_ui;
#[path = "application_session_end.rs"]
mod session_end;
#[path = "application_shader_startup.rs"]
mod shader_startup;
#[path = "application_shortcut_remote.rs"]
mod shortcut_remote;
#[path = "application_shortcut_save.rs"]
mod shortcut_save;
#[path = "application_shutdown.rs"]
mod shutdown;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_smoke.rs"]
mod smoke;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_smoke_session_fixture.rs"]
mod smoke_session_fixture;
#[path = "application_surface_admission.rs"]
mod surface_admission;
#[path = "application_surface_confirmation.rs"]
mod surface_confirmation;
#[path = "application_surface_recovery.rs"]
mod surface_recovery;
#[path = "application_surface_remount.rs"]
mod surface_remount;
#[path = "application_surface_start.rs"]
mod surface_start;
#[path = "application_tray_groups.rs"]
mod tray_groups;
#[path = "application_wake.rs"]
mod wake;
#[path = "application_watermark_remote.rs"]
mod watermark_remote;
#[path = "application_window_state.rs"]
mod window_state;
#[path = "application_workspace_autosave.rs"]
pub(super) mod workspace_autosave;
#[path = "application_workspace_checkpoint.rs"]
mod workspace_checkpoint;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
pub(super) use smoke::run as smoke;

pub(super) struct Application {
    chrome: chrome::Owner,
    pin_layout: pin_arrange::Owner,
    pub(in crate::desktop) spatial_ai_picker:
        Option<super::pin_ai_spatial::refs::ActivePickSession>,
    detached_layers: Vec<pin_layer_actions::Detached>,
    source_links: pin_layer_actions::Registry,
    capture_history: history::worker::Owner,
    edit_palette: super::edit_palette::Shared,
    history_window: Option<history::window::Window>,
    preferences_window: Option<super::preferences_dialog::Session>,
    switch_hidden_ungrouped: Vec<crate::workspace_id::UnitId>,
    active_group_filter: Vec<super::tray_groups_flyout::GroupFilterId>,
    authorization_owner: crate::device_authorization_owner::Owner,
    local_loom: crate::loom_local_connection::owner::Owner,
    loom_compute: loom_connection::compute::Owner,
    authorization: std::rc::Rc<std::cell::RefCell<super::device_authorization_ui::View>>,
    live_sessions: Vec<super::composition::live::session::Session>,
    live_freeze_job: Option<live::freeze::Pending>,
    remote_sessions: super::composition::relay::sessions::Sessions,
    surface_windows: super::surface_windows::Windows,
    #[cfg(test)]
    surface_journal_root: Option<std::path::PathBuf>,
    live_visibility: crate::live_visibility_owner::Owner,
    display_cache: std::cell::RefCell<Option<display::Cache>>,
    workspace: crate::workspace::Workspace,
    executions: crate::graph_requests::Requests,
    // Fields drop in declaration order: even abnormal exits stop notifications before reaping background tasks.
    pub(super) execution_wake: wake::Wake,
    extensions: super::extension_catalog::Owner,
    extension_commands: super::extension_commands::Owner,
    extension_shortcuts: super::extension_shortcuts::Owner,
    display_composition: std::cell::RefCell<display_composition::Cache>,
    parameter_file_job: Option<super::parameter_file_job::Job>,
    naming_import_job: Option<naming_import::Pending>,
    naming_save_job: Option<naming_save::Pending>,
    locale: locale::Owner,
    locale_remote: locale_remote::Owner,
    shortcut_remote: shortcut_remote::Owner,
    pin_interaction_remote: pin_interaction_remote::Owner,
    appearance: appearance::Shared,
    pin_interaction:
        std::rc::Rc<std::cell::Cell<otter_core::pin_interaction_policy::PinInteractionPolicy>>,
    watermark_remote: watermark_remote::Owner,
    naming_document: std::sync::Arc<crate::app_settings_document::Document>,
    art_issuers: crate::art_issuer_trust::Authority,
    naming_source: Option<std::sync::Arc<crate::settings_source::Source>>,
    naming_profile_target: Option<std::path::PathBuf>,
    naming_autosave: std::rc::Rc<std::cell::Cell<bool>>,
    ruler_options: std::rc::Rc<std::cell::Cell<crate::app_settings_document::RulerOptions>>,
    opacity_floor_locked: std::rc::Rc<std::cell::Cell<bool>>,
    ruler_update_requested: std::rc::Rc<std::cell::Cell<bool>>,
    naming_autosave_request: bool,
    pub(super) catalog: std::rc::Rc<std::cell::RefCell<super::capability_catalog::Catalog>>,
    input_jobs: super::loom_input_tasks::Tasks,
    local_arts: super::art_local_owner::Owner,
    execution_jobs: super::loom_execution_tasks::Tasks,
    shader_installation: Option<super::shader_prepare::Installation>,
    shader_cache: super::shader_recipe_cache::Cache,
    group_catalog: std::rc::Rc<std::cell::RefCell<Vec<crate::workspace::Group>>>,
    group_meta: std::rc::Rc<std::cell::RefCell<super::group_menu::Meta>>,
    pub(in crate::desktop) documents: Vec<DocumentWindow>,
    naming: std::rc::Rc<std::cell::RefCell<crate::file_naming_settings::Settings>>,
    cache_policy: std::rc::Rc<std::cell::Cell<crate::cache_policy::Policy>>,
    copy_authority: crate::desktop::copy_job::Authority,
    editable_clipboard: crate::desktop::clipboard_editable::Shared,
    restored_session: Option<restore_batch::Record>,
    retired_workflow: Option<restore_batch::workflow::retirement::Jobs>,
    retired_edits: edit_retirement::Retired,
    frozen_library: std::rc::Rc<std::cell::RefCell<super::frozen_library_ui::View>>,
    restore_job: Option<restore_batch::Job>,
    save_job: Option<(save_snapshot::Receipt, save_snapshot::job::Job)>,
    save_origin: Option<crate::workspace_id::UnitId>,
    workspace_autosave: std::rc::Rc<workspace_autosave::Control>,
    workspace_autosave_pending: Option<u64>,
    workspace_checkpoint: Option<workspace_checkpoint::Owner>,
    projection_profile: projection::profile::Owner,
    projection_receive: projection::receive::Owner,
    projection_cleanup: projection::cleanup::Owner,
    projection_sender: projection_sender::Owner,
    account_projection: account_owner::Owner,
    projection_edit: projection_edit::Owner,
    recycle_maintenance_pending: bool,
    storage_cleanup: Option<frozen_menu::settings::storage::Cleanup>,
    recycle_policy: crate::session_library::recycle::policy::Policy,
    runtime_prefs: std::cell::RefCell<crate::app_settings_document::LocalRuntimePrefs>,
    interaction_extras: std::rc::Rc<std::cell::Cell<otter_core::wave2_prefs::InteractionExtras>>,
    quick_access_prefs: std::rc::Rc<std::cell::Cell<otter_core::wave3_prefs::QuickAccessPrefs>>,
    auto_zoom_prefs: std::rc::Rc<std::cell::Cell<otter_core::wave3_prefs::AutoZoomPrefs>>,
    record_studio: super::record_entry::Studio,
    long_recorder: super::capture_input::long_capture_dialog::Recorder,
    long_capture_prefs: std::rc::Rc<std::cell::Cell<otter_core::wave3_prefs::LongCapturePrefs>>,
    delay_capture_prefs: std::rc::Rc<std::cell::Cell<otter_core::wave3_prefs::DelayCapturePrefs>>,
    vault_export_prefs: std::rc::Rc<std::cell::RefCell<otter_core::wave3_prefs::VaultExportPrefs>>,
    ai_vision_prefs: std::rc::Rc<std::cell::Cell<otter_core::wave3_prefs::AiVisionPrefs>>,
    wave3_prefs_update_requested: std::rc::Rc<std::cell::Cell<bool>>,
    group_switch_next: std::rc::Rc<std::cell::Cell<bool>>,
    group_show_all: std::rc::Rc<std::cell::Cell<bool>>,
    saved_state: Option<save_state::Stamp>,
    exit_after_save: bool,
    exit_saved: Option<exit_intent::Intent>,
    open_after_save: Option<open_session::Target>,
    instance: HINSTANCE,
    error: Option<Error>,
    hotkey_enabled: std::rc::Rc<std::cell::Cell<bool>>,
    shortcut_display: super::shortcut_registry::DisplayState,
    tray_recovery: std::rc::Rc<std::cell::Cell<bool>>,
    clear_pins: std::rc::Rc<std::cell::Cell<bool>>,
    shortcut_policy: std::rc::Rc<std::cell::RefCell<crate::shortcut_policy::Policy>>,
    long_hotkey_enabled: std::rc::Rc<std::cell::Cell<bool>>,
    live_hotkey_enabled: std::rc::Rc<std::cell::Cell<bool>>,
    capture_active: std::rc::Rc<std::cell::Cell<bool>>,
    capture_windows: std::rc::Rc<std::cell::RefCell<Vec<HWND>>>,
    modals: super::modal_scope::Scope,
    exit_requested: std::rc::Rc<std::cell::Cell<bool>>,
    exit_committed: bool,
    staged_update: Option<crate::app_updater::Staged>,
    pub(super) cli_ipc: Option<super::otter_cli_ipc::Server>,
    session_end: std::rc::Rc<super::session_end::Control>,
}

impl Application {
    #[inline(never)]
    unsafe fn collect_closed(&mut self) {
        super::sop_review_window::transfer::observe(self);
        self.reap_retired_edits();
        self.pump_outputs();
        for doc in &self.documents {
            if doc.state.live_pin.get() && !doc.is_alive() {
                if let Some(session) = self
                    .live_sessions
                    .iter_mut()
                    .find(|s| s.unit_id() == &doc.state.unit_id)
                {
                    session.stop();
                }
            }
        }
        self.collect_deleted_projections();
        self.collect_deleted_senders();
        let previous = self.documents.len();
        self.documents.retain(|document| {
            if document.is_alive() {
                return true;
            }
            if self.error.is_none() {
                self.error = document.state.error.borrow_mut().take();
            }
            self.retired_edits.take_from(&document.state);
            false
        });
        if self.documents.len() != previous {
            self.on_closed_documents_removed();
        }
    }

    #[cold]
    #[inline(never)]
    unsafe fn on_closed_documents_removed(&mut self) {
        self.retain_workspace_owners();
        if self.workspace.units().is_empty() {
            self.workspace.clear();
        }
        self.executions
            .retain_units(|id| self.workspace.contains(id));
        self.execution_jobs
            .retain_units(|id| self.workspace.contains(id));
        self.local_arts
            .retire(&self.documents, &self.workspace, &self.live_sessions);
        self.display_cache.borrow_mut().take();
        self.display_composition
            .borrow_mut()
            .retain(|id, _, _| self.documents.iter().any(|doc| doc.state.unit_id == *id));
        save_snapshot::images::prune_dead_cache();
        self.sync_capture_windows();
        self.sync_groups();
    }

    unsafe fn pending_windows(&mut self, visible: bool) -> Result<()> {
        // Acknowledge old notifications before reading the mailbox or starting new tasks, so fast completion is not merged into an old pending wakeup and lost.
        self.execution_wake.acknowledge();
        self.settle_edit_palette();
        self.process_capture_history(visible);
        self.process_restore(visible)?;
        self.sync_frozen_menu();
        // Create new HWNDs only after reaping old owners, so handle reuse cannot overlap an old owner's destruction.
        self.collect_closed();
        self.settle_pin_shake();
        self.settle_pin_click(visible);
        self.settle_group_switch(visible);
        self.process_live(visible)?;
        self.process_frozen_menu(visible)?;
        self.process_authorization();
        self.process_remote_locale();
        self.process_remote_shortcuts();
        self.settle_appearance(visible);
        self.process_pin_interaction();
        self.process_remote_watermark();
        for doc in &self.documents {
            if super::display_edit::settle(&doc.state) {
                let _ =
                    windows::Win32::Graphics::Gdi::InvalidateRect(Some(doc.window.0), None, false);
            }
        }
        self.process_catalog();
        self.sync_extension_views();
        self.process_art_requests(visible)?;
        super::quick_access_actions::poll_application(self, visible)?;
        if !self.modals.blocked() && !self.session_end.paused() && !self.exit_committed {
            super::otter_cli_dispatch::poll(
                self,
                visible,
                self.pin_interaction.get().force_redaction,
                self.capture_history.view.clone(),
            );
        }
        super::pin_ai_spatial::exec::poll_application(self, visible);
        self.process_workflow_sync();
        self.pending_link_changes();
        self.pending_parameter_files(visible)?;
        self.poll_execution_and_input_jobs(visible);
        if self
            .documents
            .iter()
            .any(|d| d.state.new_window.get() || d.state.new_pin.borrow().is_some())
        {
            self.flush_pending_window_creations(visible)?;
        }
        Ok(())
    }

    #[inline(never)]
    unsafe fn poll_execution_and_input_jobs(&mut self, visible: bool) {
        self.cancel_requested_executions();
        self.process_local_arts(visible);
        self.input_jobs
            .retain_units(|unit| self.workspace.contains(unit));
        self.input_jobs.poll();
        self.retire_preparations();
        self.collect_prepared_inputs();
        self.execution_jobs.retire_stale(&self.executions);
        self.execution_jobs.retire_changed(|unit, stamp| {
            stamp.matches_owners(unit, &self.documents, &self.live_sessions, &self.workspace)
        });
        self.execution_jobs.poll();
        self.collect_execution_updates();
        self.collect_execution_results();
        self.sync_display_frames();
        self.process_parameter_panels(visible);
        self.sync_workspace_chrome(visible);
        self.start_pending_executions();
        // Collect/reap existing tasks before scheduling the retained latest request; even the final completion notification can advance the queue.
        self.start_requested_preparations(visible);
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
impl Application {
    pub(in crate::desktop) unsafe fn test_pump_quick_access(&mut self) -> Result<()> {
        self.pending_windows(false)
    }

    pub(in crate::desktop) fn test_quick_access_state(&self) -> (bool, usize, usize) {
        let recycle_count = self
            .restored_session
            .as_ref()
            .and_then(|record| {
                crate::session_library::decode(
                    &record.original,
                    crate::session_library::Kind::RecycleBin,
                )
                .ok()
                .map(|bin| bin.entries().len())
            })
            .unwrap_or(0);
        let hist = self.capture_history.view.borrow();
        let history_count = hist.captures.len()
            + hist.data.screenshots.len()
            + usize::from(hist.encoding.is_some());
        (self.save_job.is_some(), recycle_count, history_count)
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "application_tests.rs"]
mod tests;
