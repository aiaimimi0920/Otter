//! A remote runtime policy becomes visible only after the profile publication succeeds.
use super::{locale, Application};
use crate::{
    desktop::loom_execution_signal::{reap_deadline, CompletionSignal},
    device_authorization_lease::Lease,
    loom_locale_protocol::Receipt,
    loom_pin_interaction_protocol::Request,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
    time::Instant,
};

impl crate::desktop::State {
    /// Shared by all windows. A queued Loom intent is not the applied policy.
    pub(in crate::desktop) fn force_redaction(&self) -> bool {
        self.pin_interaction.get().force_redaction
    }
}

pub(super) struct Save {
    pub(super) generation: String,
    id: String,
    cancel: Arc<AtomicBool>,
    lease: Arc<Lease>,
    ready: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<locale::SavedSettings, locale::Outcome>>>,
}
impl Save {
    pub(super) fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
        self.lease.revoke();
    }
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.worker.as_ref()?;
        reap_deadline(&self.ready)
    }
    pub(super) fn poll(&mut self, app: &mut Application) -> Option<Receipt> {
        if !self.worker.as_ref()?.is_finished() {
            return None;
        }
        let (code, revision) = match self.worker.take()?.join() {
            Ok(Ok(saved)) => {
                let settings = saved
                    .source
                    .document()
                    .pin_interaction()
                    .expect("validated pin policy");
                app.pin_interaction.set(settings.policy);
                app.naming_document = saved.source.document().clone();
                app.naming_source = Some(saved.source);
                if let Some(warning) = saved.warning {
                    eprintln!("native-pin-interaction-published: {warning}");
                }
                ("ok", Some(settings.revision))
            }
            Ok(Err(locale::Outcome::Expired)) => ("request_expired", None),
            _ => ("settings_save_failed", None),
        };
        Some(receipt(self.id.clone(), code, revision))
    }
}
impl Drop for Save {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.stop();
            let _ = worker.join();
        }
    }
}
fn receipt(id: String, code: &'static str, revision: Option<u64>) -> Receipt {
    Receipt {
        request_id: id,
        status: match (revision, code) {
            (Some(_), _) => "applied",
            (_, "pin_interaction_revision_conflict") => "conflict",
            _ => "rejected",
        },
        code,
        applied_revision: revision,
    }
}
impl Application {
    pub(super) fn start_pin_interaction_save(
        &self,
        source: String,
        request: Request,
        until: Instant,
        cancel: Arc<AtomicBool>,
        lease: Arc<Lease>,
    ) -> Result<Save, Receipt> {
        let reject = |code| receipt(request.request_id.clone(), code, None);
        if cancel.load(Ordering::Acquire) || Instant::now() >= until {
            return Err(reject("request_expired"));
        }
        if self.modals.blocked()
            || self.capture_active.get()
            || self.locale_busy()
            || self.naming_save_job.is_some()
            || self.naming_import_job.is_some()
            || self.exit_requested.get()
            || self.exit_after_save
            || self.exit_committed
            || self.checkpoint_exit_waiting()
            || self.session_end.paused()
        {
            return Err(reject("settings_busy"));
        }
        let mut document = (*self.naming_document).clone();
        let current = document
            .pin_interaction()
            .map_err(|_| reject("settings_invalid"))?;
        let revision = document
            .set_pin_interaction(
                &source,
                &request.request_id,
                request.expected_revision,
                request.policy,
            )
            .map_err(reject)?;
        if revision == current.revision {
            return Err(receipt(request.request_id, "ok", Some(revision)));
        }
        let target = self.naming_profile_target.clone();
        let disk = self.naming_source.clone();
        if target.is_none()
            || disk.as_ref().is_some_and(|s| {
                s.recovery_target().is_some() || Some(s.path()) != target.as_deref()
            })
        {
            return Err(reject("settings_read_only"));
        }
        let ready = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        let done = ready.clone();
        let notify = self.execution_wake.callback();
        let worker = std::thread::Builder::new()
            .name("otter-pin-interaction-save".into())
            .spawn(move || {
                let _done = CompletionSignal::new(done, notify);
                locale::publish_settings(disk, document, target, &signal, Some(until))
            })
            .map_err(|_| reject("settings_save_failed"))?;
        Ok(Save {
            generation: request.receiver_generation,
            id: request.request_id,
            cancel,
            lease,
            ready,
            worker: Some(worker),
        })
    }
}
