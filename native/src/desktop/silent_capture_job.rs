//! Bounded background work and publication authority shared by the silent capture actions.
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::{
    cell::Cell,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use windows::Win32::Foundation::HWND;
#[cfg(test)]
use windows::Win32::Foundation::{POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, KillTimer, SetTimer};

use crate::loom_bridge_stream::Interrupt;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "silent_capture_job_tests.rs"]
mod tests;

thread_local! {
    static GENERATION: Cell<usize> = const { Cell::new(0) };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Ticket(pub(super) usize);

impl Ticket {
    pub(super) fn current(self) -> bool {
        GENERATION.get() == self.0
    }

    pub(super) fn get() -> Self {
        Self(GENERATION.get())
    }
}

pub(super) unsafe fn supersede() -> Ticket {
    let ticket = GENERATION.with(|g| {
        let next = g.get().wrapping_add(1);
        g.set(next);
        Ticket(next)
    });
    super::silent_ocr_job::retire(None);
    super::silent_quick_save::retire(None);
    super::silent_capture_toast::hide_and_clear(true);
    ticket
}

#[derive(Default)]
pub(super) struct Stop {
    pub cancel: AtomicBool,
    pub interrupt: Mutex<Option<Interrupt>>,
}

impl Stop {
    fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(interrupt) = self
            .interrupt
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = interrupt.cancel();
        }
    }
}

struct Job<T> {
    owner: HWND,
    card: Option<u64>,
    ticket: Ticket,
    stop: Arc<Stop>,
    worker: JoinHandle<Result<T, String>>,
}

pub(super) struct Jobs<T> {
    follows_capture: bool,
    active: Option<Job<T>>,
    retired: Vec<Job<T>>,
}

impl<T: Send + 'static> Jobs<T> {
    pub(super) const fn new() -> Self {
        Self {
            follows_capture: true,
            active: None,
            retired: Vec::new(),
        }
    }

    // Document edits and explicitly requested exports are retired by their
    // own owner, not by the next unrelated silent capture.
    pub(super) const fn independent() -> Self {
        Self {
            follows_capture: false,
            active: None,
            retired: Vec::new(),
        }
    }

    fn reap(&mut self) {
        self.retired.retain(|job| !job.worker.is_finished());
    }

    pub(super) fn active_card(&self) -> Option<u64> {
        self.active.as_ref()?.card
    }

    pub(super) unsafe fn retire(
        &mut self,
        owner: Option<HWND>,
        timer: usize,
    ) -> Option<(u64, Ticket)> {
        self.reap();
        if self
            .active
            .as_ref()
            .is_some_and(|job| owner.is_none_or(|h| job.owner == h))
        {
            let job = self.active.take().expect("active job");
            let _ = KillTimer(Some(job.owner), timer);
            job.stop.cancel();
            let card = job.card.map(|id| (id, job.ticket));
            self.retired.push(job);
            return card;
        }
        None
    }

    pub(super) unsafe fn start(
        &mut self,
        owner: HWND,
        ticket: Ticket,
        timer: usize,
        name: &str,
        run: impl FnOnce(&Stop) -> Result<T, String> + Send + 'static,
    ) -> Result<(), String> {
        self.start_for_card(owner, ticket, timer, name, None, run)
    }

    // Keep the destination on the UI thread, including cancellation and worker panic paths.
    pub(super) unsafe fn start_for_card(
        &mut self,
        owner: HWND,
        ticket: Ticket,
        timer: usize,
        name: &str,
        card: Option<u64>,
        run: impl FnOnce(&Stop) -> Result<T, String> + Send + 'static,
    ) -> Result<(), String> {
        self.reap();
        // A cancelled codec or RPC may take time to reach its next checkpoint.
        // Never allow repeated captures to accumulate unbounded workers or frames.
        if (self.follows_capture && !ticket.current())
            || self.active.is_some()
            || self.retired.len() >= 2
        {
            return Err("Silent capture worker is still cancelling".into());
        }
        if SetTimer(Some(owner), timer, 50, None) == 0 {
            return Err(windows::core::Error::from_win32().to_string());
        }
        let stop = Arc::new(Stop::default());
        let worker_stop = stop.clone();
        match spawn_typed(name, move || run(&worker_stop)) {
            Ok(worker) => {
                self.active = Some(Job {
                    owner,
                    card,
                    ticket,
                    stop,
                    worker,
                });
                Ok(())
            }
            Err(error) => {
                let _ = KillTimer(Some(owner), timer);
                Err(error.to_string())
            }
        }
    }

    pub(super) unsafe fn take_result(
        &mut self,
        owner: HWND,
        timer: usize,
    ) -> Option<(Ticket, Result<T, String>)> {
        self.reap();
        if !self
            .active
            .as_ref()
            .is_some_and(|job| job.owner == owner && job.worker.is_finished())
        {
            return None;
        }
        let job = self.active.take().expect("finished job");
        let _ = KillTimer(Some(owner), timer);
        let result = job
            .worker
            .join()
            .unwrap_or_else(|_| Err("Silent capture worker failed".into()));
        ((!self.follows_capture || job.ticket.current()) && IsWindow(Some(owner)).as_bool())
            .then_some((job.ticket, result))
    }

    pub(super) fn drain(&mut self) -> Vec<JoinHandle<Result<T, String>>> {
        self.retired.drain(..).map(|job| job.worker).collect()
    }

    pub(super) fn is_active(&self) -> bool {
        self.active.is_some()
    }

    #[cfg(all(
        test,
        any(
            not(feature = "scoped-tests"),
            feature = "test-capture",
            feature = "test-loom"
        )
    ))]
    pub(super) fn pending(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|job| !job.worker.is_finished())
    }
}

#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-capture",
        feature = "test-loom"
    )
))]
pub(super) fn wait_finished(mut pending: impl FnMut() -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while pending() {
        assert!(
            std::time::Instant::now() < end,
            "silent capture worker timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}
