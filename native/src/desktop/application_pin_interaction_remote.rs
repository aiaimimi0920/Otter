//! Independently poll one authenticated receiver. An unsupported peer never disconnects Loom.
use super::{pin_interaction_save::Save, Application};
use crate::{
    loom_locale_protocol::{Receipt, POLL_INTERVAL},
    loom_locale_runtime::{Error, Job},
    loom_pin_interaction_protocol::{Report, Snapshot, PROTOCOL},
};
use otter_core::pin_interaction_policy::PinDoubleClickAction;
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Owner {
    pub(super) enabled: bool,
    target: Option<(String, String)>,
    receiver: String,
    generation: Option<String>,
    next: Option<Instant>,
    job: Option<Job<Snapshot>>,
    pending: Option<Save>,
    receipt: Option<Receipt>,
}
impl Owner {
    pub(super) fn saving(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.job
            .as_ref()
            .and_then(Job::deadline)
            .into_iter()
            .chain(self.pending.as_ref().and_then(Save::deadline))
            .chain(self.next.filter(|_| self.job.is_none() && !self.saving()))
            .min()
    }

    pub(super) fn reset(&mut self) {
        if let Some(job) = &self.job {
            job.stop();
        }
        if let Some(save) = &self.pending {
            save.stop();
        }
        self.target = None;
        self.generation = None;
        self.receiver.clear();
        self.receipt = None;
        self.next = None;
    }

    pub(super) fn shutdown(&mut self) {
        self.enabled = false;
        self.reset();
        self.job.take();
        self.pending.take();
    }

    fn retry(&mut self, error: Error, now: Instant) {
        use crate::live_relay_http::Error::Status;
        let delay = match error {
            Error::Http(Status(404 | 409)) => {
                self.generation = None;
                self.receipt = None;
                if matches!(error, Error::Http(Status(404))) {
                    Duration::from_secs(60)
                } else {
                    Duration::from_secs(15)
                }
            }
            _ => Duration::from_secs(15),
        };
        self.next = Some(now + delay);
    }

    fn due(&self, now: Instant) -> bool {
        self.job.is_none() && !self.saving() && self.next.is_some_and(|d| d <= now)
    }

    fn complete(&mut self, app: &mut Application, now: u64) {
        let Some(result) = self.job.as_mut().and_then(Job::poll) else {
            return;
        };
        let job = self.job.take().expect("completed pin interaction job");
        let Some((origin, loom)) = &self.target else {
            return;
        };
        if job.cancel.load(Ordering::Acquire) || job.lease.validate(origin, now).is_err() {
            return;
        }
        let snapshot = match result {
            Ok(value) => value,
            Err(error) => {
                self.retry(error, Instant::now());
                return;
            }
        };
        if self.receipt == job.sent_receipt {
            self.receipt = None;
        }
        self.generation = Some(snapshot.receiver_generation.clone());
        if let Some(request) = snapshot.request {
            let until = (job.started + Duration::from_millis(request.valid_for_ms))
                .min(job.authorized_until)
                .min(
                    Instant::now()
                        + Duration::from_millis(request.expires_at.saturating_sub(now).min(15_000)),
                );
            let source = format!(
                "{loom}|{}|{}",
                job.lease.device_id(),
                snapshot.receiver_generation
            );
            match app.start_pin_interaction_save(
                source,
                request,
                until,
                job.cancel.clone(),
                job.lease.clone(),
            ) {
                Ok(save) => self.pending = Some(save),
                Err(receipt) => self.receipt = Some(receipt),
            }
        }
        let delay = self
            .receipt
            .as_ref()
            .map_or(POLL_INTERVAL, |_| Duration::ZERO);
        self.next = Some(Instant::now() + delay);
    }
}
impl Application {
    pub(super) fn process_pin_interaction(&mut self) {
        if !self.pin_interaction_remote.enabled {
            return;
        }
        let now = crate::desktop::surface_windows::now_ms().unwrap_or(u64::MAX);
        let target = if self.exit_requested.get()
            || self.exit_after_save
            || self.exit_committed
            || self.checkpoint_exit_waiting()
            || self.session_end.paused()
        {
            None
        } else {
            let view = self.authorization.borrow();
            view.origin
                .as_ref()
                .zip(view.loom_id.as_ref())
                .filter(|(origin, _)| {
                    !view.closed
                        && view.connected
                        && self.authorization_owner.token(origin, now).is_some()
                })
                .map(|(origin, loom)| (origin.clone(), loom.clone()))
        };
        let mut owner = std::mem::take(&mut self.pin_interaction_remote);
        if owner.target != target {
            owner.reset();
            if target.is_some() {
                let mut bytes = [0u8; 16];
                if SystemRandom::new().fill(&mut bytes).is_ok() {
                    owner.receiver = bytes.iter().map(|b| format!("{b:02x}")).collect();
                    owner.next = Some(Instant::now());
                    owner.target = target;
                }
            }
        }
        if let Some(receipt) = owner.pending.as_mut().and_then(|save| save.poll(self)) {
            let save = owner
                .pending
                .take()
                .expect("completed pin interaction save");
            if owner.generation.as_ref() == Some(&save.generation) {
                owner.receipt = Some(receipt);
                owner.next = Some(Instant::now());
            }
            self.execution_wake.callback()();
        }
        owner.complete(self, now);
        if let Some((origin, loom)) = owner.target.clone().filter(|_| owner.due(Instant::now())) {
            owner.next = Some(Instant::now() + POLL_INTERVAL);
            let settings = self
                .naming_document
                .pin_interaction()
                .expect("validated pin policy");
            let report = Report {
                protocol: PROTOCOL,
                receiver_id: owner.receiver.clone(),
                receiver_generation: owner.generation.clone(),
                revision: settings.revision,
                policy: settings.policy,
                supported_double_click_actions: PinDoubleClickAction::ALL,
                result: owner.receipt.clone(),
            };
            if let Some((config, lease)) =
                crate::device_authorization_config::Config::from_env(&origin)
                    .ok()
                    .zip(self.authorization_owner.lease(&origin, now).ok())
            {
                owner.job = Job::exchange(
                    config,
                    lease,
                    owner.receipt.clone(),
                    self.execution_wake.callback(),
                    "otter-pin-interaction-report",
                    move |control| control.report_pin_interaction(&loom, &report),
                )
                .ok();
            }
        }
        self.pin_interaction_remote = owner;
    }
}

#[cfg(test)]
#[test]
fn unsupported_peer_is_reprobed_without_changing_target() {
    let mut owner = Owner {
        target: Some(("origin".into(), "loom".into())),
        generation: Some("old".into()),
        ..Owner::default()
    };
    let now = Instant::now();
    owner.retry(Error::Http(crate::live_relay_http::Error::Status(404)), now);
    let retry = now + Duration::from_secs(60);
    assert_eq!(owner.deadline(), Some(retry));
    assert!(!owner.due(retry - Duration::from_millis(1)));
    assert!(owner.due(retry));
    assert_eq!(owner.target.as_ref().unwrap().1, "loom");
    assert!(owner.generation.is_none());
}
