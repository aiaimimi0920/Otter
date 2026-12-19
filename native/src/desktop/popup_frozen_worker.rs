//! Bounded modal workers; their owner retains cancelled tasks until thread exit.
use crate::desktop::loom_execution_signal::{reap_deadline, CompletionSignal, Notify};
use otter_core::unwind::{AnyResult, AnyThread};
use std::{
    cell::RefCell,
    io,
    marker::PhantomData,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};

#[derive(Clone)]
struct RawSlot(Rc<RefCell<RawState>>, Option<Notify>);
enum RawState {
    Idle,
    Active,
    Retired(RawThread),
}
struct RawThread {
    handle: Option<AnyThread>,
    ready: Arc<AtomicBool>,
}
struct RawJob {
    slot: RawSlot,
    thread: Option<RawThread>,
    cancel: Arc<AtomicBool>,
}

impl Default for RawSlot {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(RawState::Idle)), None)
    }
}
impl RawSlot {
    fn is_idle(&self) -> bool {
        matches!(*self.0.borrow(), RawState::Idle)
    }
    #[inline(never)]
    fn reap(&self) {
        let mut state = self.0.borrow_mut();
        if matches!(&*state, RawState::Retired(thread) if thread.is_finished()) {
            // Only a terminated worker is joined during the application pump.
            *state = RawState::Idle;
        }
    }
    fn deadline(&self) -> Option<Instant> {
        match &*self.0.borrow() {
            RawState::Retired(thread) => reap_deadline(&thread.ready),
            _ => None,
        }
    }
    #[inline(never)]
    fn start_boxed(
        &self,
        name: &str,
        notify: Option<Notify>,
        work: Box<dyn FnOnce(&AtomicBool) -> AnyResult + Send>,
    ) -> io::Result<Option<RawJob>> {
        self.reap();
        let mut state = self.0.borrow_mut();
        if !matches!(*state, RawState::Idle) {
            return Ok(None);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let ready = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let signal = ready.clone();
        let handle = AnyThread::spawn_named(
            name,
            Box::new(move || {
                let _completion = notify.map(|notify| CompletionSignal::new(signal, notify));
                work(&stop)
            }),
        )?;
        *state = RawState::Active;
        Ok(Some(RawJob {
            slot: self.clone(),
            thread: Some(RawThread {
                handle: Some(handle),
                ready,
            }),
            cancel,
        }))
    }
}
impl RawJob {
    fn deadline(&self) -> Option<Instant> {
        self.thread.as_ref().and_then(|t| reap_deadline(&t.ready))
    }
    fn is_finished(&self) -> bool {
        self.thread.as_ref().is_some_and(RawThread::is_finished)
    }
    #[inline(never)]
    fn poll_any(&mut self) -> Option<std::thread::Result<AnyResult>> {
        if !self.is_finished() {
            return None;
        }
        let result = self.thread.take().unwrap().handle.take().unwrap().join();
        *self.slot.0.borrow_mut() = RawState::Idle;
        Some(result)
    }
}
impl Drop for RawJob {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.cancel.store(true, Ordering::Release);
            *self.slot.0.borrow_mut() = RawState::Retired(thread);
        }
    }
}
impl RawThread {
    fn is_finished(&self) -> bool {
        self.handle.as_ref().is_none_or(AnyThread::is_finished)
    }
}
impl Drop for RawThread {
    fn drop(&mut self) {
        // Normal reaping checks is_finished. If the whole owner dies, drain the
        // cancelled worker here rather than detaching it.
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub(super) struct Slot<T>(RawSlot, PhantomData<fn() -> T>);
pub(super) struct Job<T> {
    raw: RawJob,
    pub cancel: Arc<AtomicBool>,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self(RawSlot::default(), PhantomData)
    }
}
impl<T> Clone for Slot<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), PhantomData)
    }
}
impl<T> Slot<T> {
    pub(super) fn bind_notify(&mut self, notify: Notify) {
        self.0 .1 = Some(notify);
    }
    pub(super) fn is_idle(&self) -> bool {
        self.0.is_idle()
    }
    pub fn reap(&self) {
        self.0.reap();
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.0.deadline()
    }
}
impl<T: Send + 'static> Slot<T> {
    pub(super) fn start(
        &self,
        name: &str,
        notify: Option<Notify>,
        work: impl FnOnce(&AtomicBool) -> T + Send + 'static,
    ) -> io::Result<Option<Job<T>>> {
        Ok(self
            .0
            .start_boxed(
                name,
                notify,
                Box::new(move |stop| Box::new(work(stop)) as AnyResult),
            )?
            .map(|raw| {
                let cancel = raw.cancel.clone();
                Job {
                    raw,
                    cancel,
                    _marker: PhantomData,
                }
            }))
    }
}
impl<T: Send + 'static> Slot<windows::core::Result<T>> {
    /// Pixel output workers share the existing application-wide edit output quota.
    pub(super) fn start_output(
        &self,
        name: &str,
        work: impl FnOnce(&AtomicBool) -> windows::core::Result<T> + Send + 'static,
    ) -> windows::core::Result<Job<windows::core::Result<T>>> {
        use windows::{core::Error, Win32::Foundation::E_FAIL};
        let permit = crate::edit_worker_budget::Permit::acquire_output()
            .ok_or_else(|| Error::from(E_FAIL))?;
        self.start(name, self.0 .1.clone(), move |stop| {
            let _permit = permit;
            work(stop)
        })
        .map_err(|e| Error::new(E_FAIL, e.to_string()))?
        .ok_or_else(|| Error::from(E_FAIL))
    }
}
impl<T: Send + 'static> Job<T> {
    pub fn poll(&mut self) -> Option<std::thread::Result<T>> {
        self.raw
            .poll_any()
            .map(|res| res.map(|any| *any.downcast::<T>().expect("modal worker output")))
    }
}
impl<T> Job<T> {
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.raw.deadline()
    }
    #[cfg(test)]
    pub fn is_finished(&self) -> bool {
        self.raw.is_finished()
    }
}

#[cfg(test)]
impl<T: Send + 'static> Slot<T> {
    pub(super) fn retire_gated(
        &self,
        result: T,
        gate: std::sync::mpsc::Receiver<()>,
    ) -> Arc<AtomicBool> {
        let job = self
            .start("test-retired-modal", self.0 .1.clone(), move |stop| {
                gate.recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                assert!(stop.load(Ordering::Acquire));
                result
            })
            .unwrap()
            .unwrap();
        let cancel = job.cancel.clone();
        drop(job);
        cancel
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn retired_output_notifies_and_releases_unconsumed_result() {
        struct Payload(Arc<AtomicBool>);
        impl Drop for Payload {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let mut slot = Slot::default();
        let (notify, noticed) = mpsc::channel();
        slot.bind_notify(Arc::new(move || {
            let _ = notify.send(());
        }));
        let (release, gate) = mpsc::channel();
        let released = Arc::new(AtomicBool::new(false));
        let payload = Payload(released.clone());
        let job = slot
            .start_output("test-retired-output", move |stop| {
                gate.recv_timeout(Duration::from_secs(5)).unwrap();
                assert!(stop.load(Ordering::Acquire));
                Ok(payload)
            })
            .unwrap();
        drop(job);
        assert!(!slot.is_idle());
        assert!(slot.deadline().is_none());
        assert!(!released.load(Ordering::Acquire));
        release.send(()).unwrap();
        noticed.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(slot.deadline().is_some());
        let end = Instant::now() + Duration::from_secs(5);
        while !slot.is_idle() {
            assert!(Instant::now() < end);
            slot.reap();
            std::thread::yield_now();
        }
        assert!(released.load(Ordering::Acquire));
        assert!(slot.deadline().is_none());
    }

    #[test]
    fn menu_close_cancels_without_joining_and_reopen_keeps_the_same_capacity() {
        let owner = Slot::default();
        let menu = owner.clone();
        let limit = Duration::from_secs(5);
        let (release_work, wait_work) = mpsc::channel();
        let (release_notify, wait_notify) = mpsc::channel();
        let wait_notify = std::sync::Mutex::new(wait_notify);
        let (notify, notification) = mpsc::channel();
        let callback = Arc::new(move || {
            notify.send(()).unwrap();
            wait_notify.lock().unwrap().recv_timeout(limit).unwrap();
        });
        let job = menu
            .start("test-gallery-close", Some(callback), move |cancel| {
                wait_work.recv_timeout(limit).unwrap();
                assert!(cancel.load(Ordering::Acquire));
                17
            })
            .unwrap()
            .unwrap();
        let cancel = job.cancel.clone();
        drop(job);
        drop(menu);
        assert!(cancel.load(Ordering::Acquire));
        assert!(owner.deadline().is_none());
        release_work.send(()).unwrap();
        notification.recv_timeout(limit).unwrap();
        assert!(owner.deadline().is_some());
        owner.reap();
        assert!(owner
            .start("forbidden-replacement", None, |_| panic!("over capacity"))
            .unwrap()
            .is_none());
        release_notify.send(()).unwrap();
        let end = Instant::now() + limit;
        while owner.deadline().is_some() {
            assert!(Instant::now() < end);
            owner.reap();
            std::thread::yield_now();
        }
        let mut replacement = owner
            .start("test-gallery-reopen", None, |_| 42)
            .unwrap()
            .unwrap();
        let end = Instant::now() + limit;
        loop {
            if let Some(result) = replacement.poll() {
                assert_eq!(result.unwrap(), 42);
                break;
            }
            assert!(Instant::now() < end);
            std::thread::yield_now();
        }
    }
}
