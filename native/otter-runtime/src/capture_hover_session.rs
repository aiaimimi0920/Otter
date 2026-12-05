//! Nonblocking UI endpoint. One background owner per process is sufficient:
//! abandoned selectors cannot accumulate provider threads while a Job retires.
use crate::{
    capture_uia_probe::{Request, Worker},
    rect_hierarchy::Rect,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
// The top-level hit is usable immediately. This bounds only the background
// refinement of an unchanged point, including cold provider activation.
pub const REFINEMENT_LIMIT: Duration = Duration::from_millis(300);
static ACTIVE: AtomicBool = AtomicBool::new(false);
#[derive(Debug, PartialEq, Eq)]
pub enum StartError {
    Busy,
    Unavailable,
}
struct Slot;
impl Drop for Slot {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release)
    }
}
struct Work {
    id: u64,
    req: Request,
    deadline: Instant,
    obsolete: Arc<AtomicBool>,
}
// Only one producer. Replacing an obsolete reply must not retire the worker
// or queue provider results while the selector is busy repainting.
type Latest = Arc<Mutex<Option<(u64, Vec<Rect>)>>>;
impl Work {
    fn finish(&self, replies: &Latest, rects: Vec<Rect>, completed: Instant) {
        if completed < self.deadline && !self.obsolete.load(Ordering::Acquire) {
            *replies.lock().expect("geometry reply slot") = Some((self.id, rects));
        }
    }
}
pub struct Session {
    queue: SyncSender<Work>,
    replies: Latest,
    stopped: Arc<AtomicBool>,
    ready: Arc<AtomicBool>,
    next: u64,
    pending: Option<(u64, Arc<AtomicBool>, Instant)>,
}
impl Session {
    pub fn start() -> Option<Self> {
        Self::try_start().ok()
    }
    /// Only contention is retryable. Never wait for the previous child or its Job on the UI thread.
    pub fn try_start() -> Result<Self, StartError> {
        Self::start_with(|stop| Worker::start(&stop))
    }
    #[cfg(feature = "test-support")]
    pub fn start_selector_fixture_for_test() -> Result<Self, StartError> {
        Self::start_with(|_| Worker::start_selector_fixture_for_test())
    }
    #[cfg(feature = "test-support")]
    pub fn start_product_for_test(path: std::path::PathBuf) -> Option<Self> {
        Self::start_with(move |_| Worker::start_product_for_test(&path)).ok()
    }
    fn start_with(
        launch: impl Fn(&dyn Fn() -> bool) -> std::io::Result<Worker> + Send + 'static,
    ) -> Result<Self, StartError> {
        ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| StartError::Busy)?;
        let slot = Slot;
        let (session, requests, results) = Self::channels();
        let cancel = session.stopped.clone();
        let ready = session.ready.clone();
        std::thread::Builder::new()
            .name("otter-capture-geometry".into())
            .spawn(move || {
                let _slot = slot;
                let stopped = || cancel.load(Ordering::Acquire);
                let Ok(mut child) = launch(&stopped) else {
                    return;
                };
                ready.store(true, Ordering::Release);
                while let Ok(work) = requests.recv() {
                    if stopped() {
                        break;
                    }
                    let obsolete = || stopped() || work.obsolete.load(Ordering::Acquire);
                    if obsolete() || Instant::now() >= work.deadline {
                        continue;
                    }
                    // Drain an already-started reply even when the pointer has
                    // moved. Killing and cold-starting COM on every move can
                    // starve refinement; generation and deadline still fence UI.
                    let answer = child.sample(work.req, work.deadline, &stopped);
                    // A timed-out reply cannot be consumed as the next response.
                    // Retire the child off the UI thread and leave the fallback active.
                    if let Ok(rects) = answer {
                        work.finish(&results, rects, Instant::now());
                    } else {
                        ready.store(false, Ordering::Release);
                        drop(child);
                        if stopped() {
                            break;
                        }
                        let Ok(next) = launch(&stopped) else {
                            break;
                        };
                        child = next;
                        ready.store(true, Ordering::Release);
                    }
                }
                ready.store(false, Ordering::Release);
            })
            .map_err(|_| StartError::Unavailable)?;
        Ok(session)
    }
    fn channels() -> (Self, Receiver<Work>, Latest) {
        let (queue, requests) = mpsc::sync_channel(1);
        let results = Latest::default();
        let session = Self {
            queue,
            replies: results.clone(),
            ready: Default::default(),
            stopped: Default::default(),
            next: 0,
            pending: None,
        };
        (session, requests, results)
    }
    pub fn request(&mut self, req: Request, now: Instant) -> bool {
        if !self.ready.load(Ordering::Acquire) {
            return false;
        }
        let id = self.next.wrapping_add(1);
        let deadline = now + REFINEMENT_LIMIT;
        let obsolete = Arc::new(AtomicBool::new(false));
        if self
            .queue
            .try_send(Work {
                id,
                req,
                deadline,
                obsolete: obsolete.clone(),
            })
            .is_err()
        {
            return false;
        }
        self.next = id;
        self.invalidate();
        self.pending = Some((id, obsolete, deadline));
        true
    }
    pub fn invalidate(&mut self) {
        if let Some((_, obsolete, _)) = self.pending.take() {
            obsolete.store(true, Ordering::Release);
        }
    }
    pub fn poll(&mut self) -> Option<Vec<Rect>> {
        let (id, rects) = self.replies.try_lock().ok()?.take()?;
        let (expected, _, deadline) = self.pending.as_ref()?;
        if id != *expected {
            return None;
        }
        // A timely reply can sit in the slot while the selector is not pumping.
        let current = Instant::now() < *deadline;
        self.pending = None;
        current.then_some(rects)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timely_reply_is_discarded_when_the_selector_resumes_after_its_deadline() {
        let (mut session, requests, replies) = Session::channels();
        session.ready.store(true, Ordering::Release);
        let before = Instant::now() - REFINEMENT_LIMIT;
        assert!(session.request(
            Request {
                hwnd: 2,
                pid: 3,
                point: [4, 5]
            },
            before
        ));
        let work = requests.try_recv().unwrap();
        work.finish(&replies, vec![[1, 2, 10, 20]], before);
        assert!(
            replies.lock().unwrap().is_some(),
            "the result arrived on time"
        );
        assert!(session.poll().is_none());
    }
    #[test]
    fn late_provider_and_exit_never_wait_or_publish_stale_geometry() {
        let (mut s, requests, results) = Session::channels();
        s.ready.store(true, Ordering::Release);
        let now = Instant::now();
        let req = Request {
            hwnd: 2,
            pid: 3,
            point: [4, 5],
        };
        assert!(s.request(req, now));
        let work = requests.try_recv().unwrap();
        assert_eq!(work.deadline, now + REFINEMENT_LIMIT);
        assert!(s.poll().is_none());
        let late = now + crate::capture_uia_probe::BUDGET + Duration::from_millis(1);
        work.finish(&results, vec![[0, 0, 8, 8]], late);
        assert_eq!(s.poll(), Some(vec![[0, 0, 8, 8]]));
        assert!(s.request(req, now));
        let work = requests.try_recv().unwrap();
        work.finish(&results, vec![[0, 0, 8, 8]], work.deadline);
        assert!(s.poll().is_none());
        assert!(s.request(req, now));
        let old = requests.try_recv().unwrap();
        // A timely result is already queued when the selector moves.
        old.finish(&results, vec![], now);
        s.invalidate();
        assert!(old.obsolete.load(Ordering::Acquire));
        assert!(s.request(req, now));
        let new = requests.try_recv().unwrap();
        assert!(s.poll().is_none());
        new.finish(&results, vec![[1, 2, 10, 20]], now);
        old.finish(&results, vec![], now);
        assert_eq!(s.poll(), Some(vec![[1, 2, 10, 20]]));
        let stopped = s.stopped.clone();
        drop(s);
        assert!(stopped.load(Ordering::Acquire));
        assert!(requests.recv().is_err());
    }
}
