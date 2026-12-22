//! Application-wide preferences transaction: modal drafts leave the source baseline unchanged,
//! confirmation live-applies general/watermark/shortcut/interaction/naming/storage/network/about
//! changes and queues any requested library clears through the single save-worker slot.
use super::*;
use crate::desktop::preferences_dialog::{
    self, Draft, GeneralDraft, InteractionsDraft, Page, StorageClears, StorageStats,
};
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
use crate::session_library::recycle::policy::Policy;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "application_recycle_settings_smoke.rs"]
pub(in crate::desktop::application) mod smoke;

impl Application {
    pub(in crate::desktop::application) fn preferences_profile_dir(
        &self,
    ) -> Option<std::path::PathBuf> {
        self.capture_history
            .view
            .borrow()
            .profile_root
            .clone()
            .or_else(crate::desktop::paired_watermark::profile::root)
    }

    #[cfg(any(test, debug_assertions, feature = "smoke-test"))]
    pub(in crate::desktop::application) fn snapshot_preferences_draft(&self) -> Result<Draft> {
        self.preferences_from_snapshot(crate::autostart::Snapshot::current().ok().as_ref())
    }

    fn preferences_from_snapshot(
        &self,
        startup: Option<&crate::autostart::Snapshot>,
    ) -> Result<Draft> {
        let profile_dir = self.preferences_profile_dir();
        let watermark = crate::desktop::export_job::ExportPreference::load(profile_dir.as_deref())
            .map(|p| p.mark)
            .map_err(|e| Error::new(E_FAIL, e))?;
        let (temp_bytes, temp_files) = profile_dir
            .as_deref()
            .map(crate::clipboard_cache::inspect_usage)
            .unwrap_or((0, 0));
        let (recycle_count, favorite_count) = self
            .restored_session
            .as_ref()
            .map(|record| {
                let count = |kind| {
                    crate::session_library::decode(&record.original, kind)
                        .map(|lib| lib.entries().len())
                        .unwrap_or(0)
                };
                (
                    count(crate::session_library::Kind::RecycleBin),
                    count(crate::session_library::Kind::ReferenceLibrary),
                )
            })
            .unwrap_or((0, 0));
        let history_count = self.capture_history.view.borrow().data.screenshots.len();
        let (beautify_template, beautify_presets) = self
            .naming_document
            .beautify_preferences()
            .map_err(|e| Error::new(E_FAIL, e))?;
        Ok(Draft {
            general: GeneralDraft {
                language: crate::ui_text::current_language(),
                autostart: startup.and_then(|snapshot| snapshot.enabled_for_current_exe().ok()),
                beautify_template,
                beautify_presets,
            },
            watermark,
            interactions: InteractionsDraft {
                pin_interaction: self.pin_interaction.get(),
                opacity_floor_locked: self.opacity_floor_locked.get(),
                rulers: self.ruler_options.get(),
            },
            naming: self.naming.borrow().clone(),
            cache: self.cache_policy.get(),
            recycle: self.recycle_policy,
            shortcuts: self.shortcut_policy.borrow().clone(),
            runtime_prefs: self.runtime_prefs.borrow().clone(),
            storage_stats: StorageStats {
                profile_dir,
                temp_bytes,
                temp_files,
                recycle_count,
                favorite_count,
                history_count,
            },
            storage_clears: StorageClears::default(),
            restart_for_update: None,
        })
    }

    pub(in crate::desktop::application) unsafe fn process_recycle_settings(
        &mut self,
        visible: bool,
    ) -> Result<()> {
        if !self.modals.blocked() {
            let (request, page, anchor) = {
                let mut view = self.frozen_library.borrow_mut();
                (
                    view.configure_recycle.take(),
                    std::mem::take(&mut view.preferences_page),
                    view.preferences_anchor.take(),
                )
            };
            if let Some(unit) = request {
                if let Some(session) = &mut self.preferences_window {
                    session.focus_page(page, visible);
                } else if self.preferences_busy() {
                    let err = Err(Error::new(
                        E_ABORT,
                        "Workspace is busy during recycle settings request",
                    ));
                    self.reference_result(err, visible)?;
                } else {
                    let anchor_hwnd = self.source_window(&unit).or_else(|| {
                        self.documents
                            .iter()
                            .find(|d| d.is_alive())
                            .map(|d| d.window.0)
                    });
                    if let Some(hwnd) = anchor_hwnd {
                        let startup = crate::autostart::Snapshot::current().ok();
                        match self.preferences_from_snapshot(startup.as_ref()) {
                            Ok(before) => {
                                let source = self.naming_document.clone();
                                self.preferences_window = preferences_dialog::Session::open(
                                    hwnd, page, anchor, before, startup, source, visible,
                                );
                            }
                            Err(err) => self.reference_result(Err(err), visible)?,
                        }
                    }
                }
            }
        }
        let outcome = self
            .preferences_window
            .as_mut()
            .map(|session| session.poll());
        match outcome {
            Some(preferences_dialog::Poll::Cancelled) => {
                self.preferences_window = None;
            }
            Some(preferences_dialog::Poll::Applied {
                before,
                next,
                startup,
                source,
            }) => {
                self.preferences_window = None;
                let result = self.commit_preferences(*before, *next, startup, source);
                self.reference_result(result, visible)?;
            }
            Some(preferences_dialog::Poll::Open) | None => {}
        }
        Ok(())
    }

    #[cfg(any(test, debug_assertions, feature = "smoke-test"))]
    unsafe fn edit_recycle_settings_with(
        &mut self,
        choose: impl FnOnce(&Self, HWND, Policy) -> Option<Policy>,
    ) -> Result<()> {
        self.edit_preferences_with(|app, hwnd, _, _, mut old| {
            old.recycle = choose(app, hwnd, old.recycle)?;
            Some(old)
        })
    }

    fn preferences_busy(&self) -> bool {
        self.save_job.is_some()
            || self.restore_job.is_some()
            || self.exit_requested.get()
            || self.exit_after_save
            || self.exit_committed
            || self.checkpoint_exit_waiting()
            || self.locale_blocks_exit()
            || self.naming_import_job.is_some()
            || self.session_end.paused()
    }

    pub(in crate::desktop::application) unsafe fn edit_preferences_with(
        &mut self,
        choose: impl FnOnce(&Self, HWND, Page, Option<POINT>, Draft) -> Option<Draft>,
    ) -> Result<()> {
        if self.modals.blocked() {
            return Ok(());
        }
        let (request, page, anchor) = {
            let mut view = self.frozen_library.borrow_mut();
            (
                view.configure_recycle.take(),
                std::mem::take(&mut view.preferences_page),
                view.preferences_anchor.take(),
            )
        };
        let Some(unit) = request else {
            return Ok(());
        };
        if self.preferences_busy() {
            return Err(Error::new(
                E_ABORT,
                "Workspace is busy during recycle settings request",
            ));
        }
        let hwnd = self
            .source_window(&unit)
            .ok_or_else(|| Error::new(E_ABORT, "Recycle settings requester closed"))?;
        let startup = crate::autostart::Snapshot::current().ok();
        let before = self.preferences_from_snapshot(startup.as_ref())?;
        let source = self.naming_document.clone();
        let Some(next) = choose(self, hwnd, page, anchor, before.clone()) else {
            return Ok(());
        };
        self.commit_preferences(before, next, startup, source)
    }

    unsafe fn commit_preferences(
        &mut self,
        before: Draft,
        next: Draft,
        startup: Option<crate::autostart::Snapshot>,
        source: std::sync::Arc<crate::app_settings_document::Document>,
    ) -> Result<()> {
        if self.preferences_busy() || !self.documents.iter().any(|d| d.is_alive()) {
            return Err(Error::new(E_ABORT, "Preferences owner changed or busy"));
        }
        let persist = before.shortcuts != next.shortcuts
            || before.interactions != next.interactions
            || before.runtime_prefs != next.runtime_prefs
            || before.general.language != next.general.language
            || before.general.beautify_template != next.general.beautify_template
            || before.general.beautify_presets != next.general.beautify_presets;
        // Workspace draft edits invalidate a staged naming save at publication. They must
        // not be blocked by it, but never race another profile writer or external action.
        if self.naming_save_job.is_some()
            && (persist
                || next.general.autostart != before.general.autostart
                || next.watermark != before.watermark
                || next.storage_clears != StorageClears::default()
                || next.restart_for_update.is_some())
        {
            return Err(Error::new(E_ABORT, "Settings save in progress"));
        }
        if let Some(stage) = next.restart_for_update {
            self.staged_update = Some(
                std::sync::Arc::try_unwrap(stage)
                    .map_err(|_| Error::new(E_ABORT, "Update already in use"))?,
            );
            self.exit_requested.set(true);
            let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            return Ok(());
        }
        next.naming
            .validate()
            .map_err(|error| Error::new(E_INVALIDARG, format!("{error:?}")))?;
        next.cache
            .validate()
            .map_err(|error| Error::new(E_INVALIDARG, error))?;
        next.recycle
            .validate()
            .map_err(|error| Error::new(E_INVALIDARG, error))?;
        next.shortcuts
            .validate()
            .map_err(|error| Error::new(E_INVALIDARG, error))?;
        next.runtime_prefs
            .validate()
            .map_err(|error| Error::new(E_INVALIDARG, error))?;
        if !next.watermark.valid() {
            return Err(Error::new(E_INVALIDARG, "Invalid watermark settings"));
        }
        // Per-field conflict check so concurrent pin interactions while Preferences is open
        // never abort unrelated Preferences edits.
        let conflict = self.preferences_profile_dir() != before.storage_stats.profile_dir
            || (next.general.language != before.general.language
                && crate::ui_text::current_language() != before.general.language)
            || (next.general.autostart != before.general.autostart
                && startup != crate::autostart::Snapshot::current().ok())
            || (next.recycle != before.recycle && self.recycle_policy != before.recycle)
            || (next.cache != before.cache && self.cache_policy.get() != before.cache)
            || (next.naming != before.naming && *self.naming.borrow() != before.naming)
            || (next.shortcuts != before.shortcuts
                && *self.shortcut_policy.borrow() != before.shortcuts)
            || (next.interactions.pin_interaction != before.interactions.pin_interaction
                && self.pin_interaction.get() != before.interactions.pin_interaction)
            || (next.interactions.opacity_floor_locked != before.interactions.opacity_floor_locked
                && self.opacity_floor_locked.get() != before.interactions.opacity_floor_locked)
            || (next.interactions.rulers != before.interactions.rulers
                && self.ruler_options.get() != before.interactions.rulers)
            || (next.runtime_prefs != before.runtime_prefs
                && *self.runtime_prefs.borrow() != before.runtime_prefs)
            || (persist && !std::sync::Arc::ptr_eq(&source, &self.naming_document));
        if conflict {
            return Err(Error::new(
                E_ABORT,
                "Recycle preferences changed during dialog",
            ));
        }
        let document = if persist {
            if self
                .naming_source
                .as_ref()
                .is_some_and(|s| s.recovery_target().is_some())
                || (self.naming_source.is_none() && self.naming_profile_target.is_none())
            {
                return Err(Error::new(E_ABORT, "Settings profile is read-only"));
            }
            Some(
                self.preferences_document(&before, &next)
                    .map_err(|e| Error::new(E_INVALIDARG, e))?,
            )
        } else {
            None
        };
        let held = if next.shortcuts != before.shortcuts {
            self.apply_local_shortcuts(next.shortcuts.clone())
                .map_err(|e| Error::new(E_FAIL, e))?
        } else {
            None
        };
        let mut changes = Box::new(Pending {
            before,
            next,
            held,
            watermark_change: None,
            startup: None,
        });
        if let Err(error) = changes.apply_external(startup) {
            return Err(changes.rollback(self, error));
        }
        if let Some(document) = document {
            if let Err((changes, error)) = self.start_preferences_save(document, changes) {
                return Err(changes.rollback(self, error));
            }
        } else {
            self.finish_preferences(changes.before, changes.next);
        }
        Ok(())
    }

    fn preferences_document(
        &self,
        before: &Draft,
        next: &Draft,
    ) -> std::result::Result<crate::app_settings_document::Document, String> {
        // Naming/cache/recycle are workspace drafts with a separate explicit save policy.
        let mut document = (*self.naming_document).clone();
        if next.general.language != before.general.language {
            let revision = self
                .display_language_status()
                .revision
                .checked_add(1)
                .ok_or("Language revision overflow")?;
            document.set_display_language(next.general.language, revision, None)?;
        }
        if next.general.beautify_template != before.general.beautify_template
            || next.general.beautify_presets != before.general.beautify_presets
        {
            let balance = next.general.beautify_presets.active_slot().auto_balance;
            document.set_export_beautify_memory(
                next.general.beautify_template.clone().map(|t| (t, balance)),
            )?;
        }
        if next.general.beautify_presets != before.general.beautify_presets {
            document.set_export_beautify_presets(next.general.beautify_presets.clone())?;
        }
        next.write_local_changes(before, &mut document)?;
        Ok(document)
    }

    unsafe fn finish_preferences(&mut self, before: Draft, next: Draft) {
        // Other documents can still change ruler/opacity defaults while the worker is running.
        if self.pin_interaction.get() == before.interactions.pin_interaction {
            self.pin_interaction.set(next.interactions.pin_interaction);
        }
        if self.opacity_floor_locked.get() == before.interactions.opacity_floor_locked {
            self.opacity_floor_locked
                .set(next.interactions.opacity_floor_locked);
        }
        if self.ruler_options.get() == before.interactions.rulers {
            self.ruler_options.set(next.interactions.rulers);
        }
        if *self.runtime_prefs.borrow() == before.runtime_prefs {
            let next_edge = next.runtime_prefs.interactions.edge_hide;
            let edge_changed = next_edge != before.runtime_prefs.interactions.edge_hide;
            self.interaction_extras.set(next.runtime_prefs.interactions);
            crate::desktop::pin_edge_hide::set_live_prefs(next_edge);
            self.apply_wave3_runtime_prefs(&next.runtime_prefs);
            if edge_changed {
                for doc in &self.documents {
                    if doc.is_alive() {
                        crate::desktop::pin_edge_hide::sync_prefs(
                            doc.window.0,
                            &doc.state,
                            next_edge,
                        );
                    }
                }
                for session in &self.live_sessions {
                    session.sync_edge_prefs(next_edge);
                }
            }
            *self.runtime_prefs.borrow_mut() = next.runtime_prefs;
        }
        if next.general.language != before.general.language {
            self.refresh_display_language();
        }
        if next.general.beautify_template != before.general.beautify_template
            || next.general.beautify_presets != before.general.beautify_presets
        {
            self.refresh_appearance_context();
        }
        if *self.naming.borrow() == before.naming {
            *self.naming.borrow_mut() = next.naming;
        }
        if self.cache_policy.get() == before.cache {
            self.cache_policy.set(next.cache);
        }
        if next.recycle != before.recycle && self.recycle_policy == before.recycle {
            self.recycle_policy = next.recycle;
            self.schedule_recycle_maintenance();
        }
        if next.storage_clears.history {
            self.capture_history.view.borrow_mut().clear_screenshots();
            self.capture_history.poll();
        }
        if next.storage_clears.recycle {
            self.schedule_library_clear(crate::session_library::Kind::RecycleBin);
        }
        if next.storage_clears.favorites {
            self.schedule_library_clear(crate::session_library::Kind::ReferenceLibrary);
        }
    }
}

pub(in crate::desktop::application) struct Pending {
    before: Draft,
    next: Draft,
    held: Option<crate::desktop::shortcut_registry::Chords>,
    watermark_change: Option<crate::desktop::paired_watermark::profile::LocalChange>,
    startup: Option<crate::autostart::Change>,
}
impl Pending {
    fn apply_external(
        &mut self,
        startup: Option<crate::autostart::Snapshot>,
    ) -> std::result::Result<(), String> {
        if self.next.watermark != self.before.watermark {
            let root = self
                .before
                .storage_stats
                .profile_dir
                .as_deref()
                .ok_or("No watermark profile")?;
            self.watermark_change = Some(
                crate::desktop::paired_watermark::profile::write_local_settings(
                    root,
                    &self.before.watermark,
                    &self.next.watermark,
                )?,
            );
        }
        if self.next.general.autostart != self.before.general.autostart {
            let enabled = self
                .next
                .general
                .autostart
                .ok_or("Startup setting not available")?;
            self.startup = Some(
                startup
                    .ok_or("Cannot read startup settings")?
                    .change(enabled)
                    .map_err(|e| e.to_string())?,
            );
        }
        Ok(())
    }
    unsafe fn rollback(self, app: &Application, error: String) -> Error {
        let mut failures = vec![error];
        if let Some(change) = self.startup {
            if let Err(e) = change.rollback() {
                failures.push(format!("Startup rollback: {e}"));
            }
        }
        if let Some(change) = self.watermark_change {
            if let Err(e) = change.rollback() {
                failures.push(format!("Watermark rollback: {e}"));
            }
        }
        if let Some(held) = self.held {
            if let Err(e) = app.switch_shortcuts(self.before.shortcuts, Some(held)) {
                failures.push(format!("Shortcut rollback: {e}"));
            }
        }
        Error::new(E_FAIL, failures.join("; "))
    }
    pub(in crate::desktop::application) unsafe fn settle(
        self,
        app: &mut Application,
        result: std::result::Result<locale::SavedSettings, locale::Outcome>,
    ) -> Result<()> {
        match result {
            Ok(saved) => {
                app.naming_document = saved.source.document().clone();
                app.naming_source = Some(saved.source);
                app.finish_preferences(self.before, self.next);
                if let Some(warning) = saved.warning {
                    eprintln!("native-preferences-published: {warning}");
                }
                Ok(())
            }
            Err(error) => Err(self.rollback(app, format!("Preferences save: {error:?}"))),
        }
    }
}
