//! One bounded background operation per application. Never abandon an accepted local revocation on exit.
use crate::{
    desktop::loom_execution_signal::{reap_deadline, CompletionSignal, Notify},
    loom_compute::consent::{self, Choice, Grant, Scope},
};
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::{
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};

pub(super) struct Job {
    pub scope: Arc<Scope>,
    pub profile: PathBuf,
    pub revoke: bool,
    pub loading: bool,
    ready: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<io::Result<Option<Grant>>>>,
}

impl Job {
    pub(super) fn start(
        profile: PathBuf,
        scope: Arc<Scope>,
        choice: Option<Choice>,
        notify: Notify,
    ) -> io::Result<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        let ready = Arc::new(AtomicBool::new(false));
        let loading = choice.is_none();
        let revoke = choice.as_ref().is_some_and(Choice::revokes);
        let signal = cancel.clone();
        let completed = ready.clone();
        let root = profile.clone();
        let selected = scope.clone();
        let thread = spawn_typed("otter-loom-compute-consent", move || {
            let _completion = CompletionSignal::new(completed, notify);
            consent::apply(&root, &selected, choice, &signal)
        })?;
        Ok(Self {
            scope,
            profile,
            revoke,
            loading,
            ready,
            cancel,
            thread: Some(thread),
        })
    }

    pub(super) fn cancel(&self) {
        if !self.revoke {
            self.cancel.store(true, Ordering::Release);
        }
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        reap_deadline(&self.ready)
    }

    pub(super) fn poll(&mut self) -> Option<io::Result<Option<Grant>>> {
        if !self.thread.as_ref()?.is_finished() {
            return None;
        }
        self.finish()
    }

    pub(super) fn finish(&mut self) -> Option<io::Result<Option<Grant>>> {
        Some(
            self.thread
                .take()?
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("Consent worker panicked"))),
        )
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
        let _ = self.finish();
    }
}
