//! Configuration Save As workers encode/stage without background publication; UI consumes Staged after evidence validation.
use super::loom_execution_signal::{CompletionSignal, Notify};
use crate::{
    app_settings_document::Document, file_naming_settings::Settings, session_file_write::Staged,
};
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub(super) struct Job {
    cancel: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<Ready, String>>>,
}
pub(super) enum Ready {
    New(Staged, Arc<crate::settings_source::Source>),
    Update(crate::settings_update::Prepared),
}
impl Job {
    pub fn start(
        path: PathBuf,
        source: Arc<Document>,
        naming: Option<Settings>,
        policy: crate::cache_policy::Policy,
        recycle: crate::session_library::recycle::policy::Policy,
        rulers: crate::app_settings_document::RulerOptions,
        opacity_floor_locked: bool,
        shortcuts: crate::shortcut_policy::Policy,
        pin_interaction: otter_core::pin_interaction_policy::PinInteractionPolicy,
        runtime_prefs: crate::app_settings_document::LocalRuntimePrefs,
        create_parent: bool,
        notify: Notify,
    ) -> std::io::Result<Self> {
        Self::spawn(notify, move |signal| {
            // Copy bounded configurations only on explicit saves, never in UI hot paths or while idle.
            let mut document = (*source).clone();
            if let Some(naming) = naming {
                document.set_naming(naming)?;
                document.set_cache_policy(policy)?;
                document.set_recycle_policy(recycle)?;
            }
            document.set_ruler_options(rulers)?;
            document.set_pin_opacity_floor_locked(opacity_floor_locked);
            document.set_local_shortcuts(shortcuts)?;
            document.set_local_pin_interaction(pin_interaction)?;
            document.set_local_runtime_prefs(runtime_prefs)?;
            let next = crate::settings_source::Source::from_document(path.clone(), document)?;
            if create_parent {
                if signal.load(Ordering::Acquire) {
                    return Err("Naming save cancelled".into());
                }
                let parent = path.parent().ok_or("Missing profile directory")?;
                crate::profile_directory::validate(parent).map_err(|e| e.to_string())?;
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                crate::profile_directory::validate(parent).map_err(|e| e.to_string())?;
            }
            let staged = Staged::prepare_bytes(&path, next.bytes().clone(), signal)
                .map_err(|e| e.to_string())?;
            Ok(Ready::New(staged, next))
        })
    }
    pub fn start_update(
        source: Arc<crate::settings_source::Source>,
        naming: Option<Settings>,
        policy: crate::cache_policy::Policy,
        recycle: crate::session_library::recycle::policy::Policy,
        rulers: crate::app_settings_document::RulerOptions,
        opacity_floor_locked: bool,
        shortcuts: crate::shortcut_policy::Policy,
        pin_interaction: otter_core::pin_interaction_policy::PinInteractionPolicy,
        runtime_prefs: crate::app_settings_document::LocalRuntimePrefs,
        notify: Notify,
    ) -> std::io::Result<Self> {
        Self::spawn(notify, move |signal| {
            let prepared = if let Some(naming) = naming {
                crate::settings_update::Prepared::prepare_with_policy(
                    &source,
                    naming,
                    policy,
                    recycle,
                    rulers,
                    opacity_floor_locked,
                    shortcuts,
                    pin_interaction,
                    runtime_prefs,
                    signal,
                )
            } else {
                // Ruler/opacity/shortcut/interaction/runtime updates do not implicitly enable naming/cache autosave.
                let mut document = (**source.document()).clone();
                document.set_ruler_options(rulers)?;
                document.set_pin_opacity_floor_locked(opacity_floor_locked);
                document.set_local_shortcuts(shortcuts)?;
                document.set_local_pin_interaction(pin_interaction)?;
                document.set_local_runtime_prefs(runtime_prefs)?;
                crate::settings_update::Prepared::prepare_document(&source, document, signal)
            };
            prepared.map(Ready::Update)
        })
    }
    fn spawn(
        notify: Notify,
        operation: impl FnOnce(&AtomicBool) -> Result<Ready, String> + Send + 'static,
    ) -> std::io::Result<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let ready = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        let completed = ready.clone();
        let worker = spawn_typed("otter-naming-save", move || {
            let _completion = CompletionSignal::new(completed, notify);
            if signal.load(Ordering::Acquire) {
                return Err("Naming save cancelled".into());
            }
            operation(&signal)
        })?;
        Ok(Self {
            cancel,
            ready,
            worker: Some(worker),
        })
    }
    pub fn poll(&mut self) -> Option<Result<Ready, String>> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        Some(
            self.worker
                .take()?
                .join()
                .map_err(|_| "Naming save worker panicked".into())
                .and_then(|result| result),
        )
    }
    pub fn deadline(&self) -> Option<std::time::Instant> {
        self.worker.as_ref()?;
        super::loom_execution_signal::reap_deadline(&self.ready)
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            // Unpublished Staged returned by join drops with results, cleaning only this task's temporary files.
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::loom_execution_tasks::reap_fixture::{wait_finished, Gate, WAIT};

    #[test]
    fn notification_tail_does_not_block_settings_save_poll() {
        let gate = Gate::new(|| {});
        let mut job = Job::spawn(gate.notify, |_| Err("injected settings error".into())).unwrap();
        gate.noticed.recv_timeout(WAIT).unwrap();
        assert!(job.deadline().is_some());
        assert!(job.poll().is_none());
        gate.release.send(()).unwrap();
        wait_finished(job.worker.as_ref().unwrap());
        assert_eq!(
            job.poll().unwrap().err().as_deref(),
            Some("injected settings error")
        );
        assert!(job.deadline().is_none());
    }
}
