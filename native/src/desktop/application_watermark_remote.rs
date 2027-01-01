//! One cancellable profile exchange, only while the application owns an active paired connection.
use super::Application;
use crate::{
    desktop::paired_watermark::{profile, Exchange},
    device_authorization_config::Config,
    live_relay_http,
    loom_locale_protocol::POLL_INTERVAL,
    loom_locale_runtime::{Error, Job},
};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Owner {
    pub enabled: bool,
    target: Option<(String, String)>,
    receiver: String,
    revision_key: Option<hmac::Key>,
    next: Option<Instant>,
    job: Option<Job<Exchange>>,
    exchange: Exchange,
}

impl Owner {
    fn select(&mut self, target: Option<(String, String)>) {
        if self.target == target {
            return;
        }
        if let Some(job) = &self.job {
            job.stop();
        }
        self.exchange = Exchange::default();
        self.revision_key = None;
        self.target = None;
        self.next = None;
        if target.is_some() {
            let mut random = [0u8; 48];
            if SystemRandom::new().fill(&mut random).is_ok() {
                self.receiver = random[..16].iter().map(|b| format!("{b:02x}")).collect();
                self.revision_key = Some(hmac::Key::new(hmac::HMAC_SHA256, &random[16..]));
                self.target = target;
                self.next = Some(Instant::now());
            }
        }
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        match &self.job {
            Some(job) => job.deadline(),
            None => self.next,
        }
    }

    pub(super) fn shutdown(&mut self) {
        self.enabled = false;
        self.select(None);
        self.job.take();
    }
}

impl Application {
    pub(super) fn active_paired_remote_target(&self, now: u64) -> Option<(String, String)> {
        if self.exit_requested.get()
            || self.exit_after_save
            || self.exit_committed
            || self.checkpoint_exit_waiting()
            || self.session_end.paused()
        {
            return None;
        }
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
    }

    pub(super) fn process_remote_watermark(&mut self) {
        if self.watermark_remote.enabled {
            self.service_remote_watermark();
        }
    }

    #[inline(never)]
    fn service_remote_watermark(&mut self) {
        let now = crate::desktop::surface_windows::now_ms().unwrap_or(u64::MAX);
        let target = self.active_paired_remote_target(now);
        let owner = &mut self.watermark_remote;
        owner.select(target);
        if let Some(result) = owner.job.as_mut().and_then(Job::poll) {
            owner.job.take();
            if owner.target.is_some() {
                match result {
                    Ok(exchange) => {
                        owner.next = Some(
                            Instant::now()
                                + if exchange.completed.is_some() {
                                    Duration::ZERO
                                } else {
                                    POLL_INTERVAL
                                },
                        );
                        owner.exchange = exchange;
                    }
                    Err(Error::Revoked) => {}
                    Err(Error::Http(live_relay_http::Error::Status(409))) => {
                        owner.exchange = Exchange::default();
                        owner.next = Some(Instant::now() + POLL_INTERVAL);
                    }
                    Err(_) => owner.next = Some(Instant::now() + Duration::from_secs(5)),
                }
            }
        }
        if owner.job.is_some() || !owner.next.is_some_and(|next| next <= Instant::now()) {
            return;
        }
        let Some((origin, loom)) = owner.target.clone() else {
            return;
        };
        owner.next = Some(Instant::now() + POLL_INTERVAL);
        if let Some((root, (config, lease))) = profile::root().zip(
            Config::from_env(&origin)
                .ok()
                .zip(self.authorization_owner.lease(&origin, now).ok()),
        ) {
            let receiver = owner.receiver.clone();
            let revision_key = owner
                .revision_key
                .clone()
                .expect("selected receiver owns key");
            let exchange = owner.exchange.clone();
            owner.job = Job::exchange(
                config,
                lease,
                None,
                self.execution_wake.callback(),
                "otter-watermark-report",
                move |control| {
                    crate::loom_watermark_http::exchange_watermark(
                        control,
                        &loom,
                        &receiver,
                        &root,
                        &revision_key,
                        exchange,
                    )
                },
            )
            .ok();
        }
    }
}
