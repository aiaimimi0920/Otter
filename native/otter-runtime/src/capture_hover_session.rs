//! Nonblocking UI endpoint. One background owner per process is sufficient:
//! abandoned selectors cannot accumulate provider threads while a Job retires.
use crate::{
    capture_uia_probe::{Request, Worker, BUDGET},
    rect_hierarchy::Rect,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    time::Instant,
};
static ACTIVE: AtomicBool = AtomicBool::new(false);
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
}
// Only one producer. Replacing an obsolete reply must not retire the worker
// or queue provider results while the selector is busy repainting.
type Latest = Arc<Mutex<Option<(u64, Vec<Rect>)>>>;
impl Work {
    fn finish(&self, replies: &Latest, rects: Vec<Rect>, completed: Instant) {
        if completed < self.deadline {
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
    pending: Option<u64>,
}
impl Session {
    pub fn start() -> Option<Self> {
        ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()?;
        let slot = Slot;
        let (session, requests, results) = Self::channels();
        let cancel = session.stopped.clone();
        let ready = session.ready.clone();
        std::thread::Builder::new()
            .name("otter-capture-geometry".into())
            .spawn(move || {
                let _slot = slot;
                let stopped = || cancel.load(Ordering::Acquire);
                let Ok(mut child) = Worker::start(&stopped) else {
                    return;
                };
                ready.store(true, Ordering::Release);
                while let Ok(work) = requests.recv() {
                    if stopped() {
                        break;
                    }
                    if Instant::now() >= work.deadline {
                        continue;
                    }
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
                        let Ok(next) = Worker::start(&stopped) else {
                            break;
                        };
                        child = next;
                        ready.store(true, Ordering::Release);
                    }
                }
                ready.store(false, Ordering::Release);
            })
            .ok()?;
        Some(session)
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
        let deadline = now + BUDGET;
        if self.queue.try_send(Work { id, req, deadline }).is_err() {
            return false;
        }
        self.next = id;
        self.pending = Some(id);
        true
    }
    pub fn invalidate(&mut self) {
        self.pending = None;
    }
    pub fn poll(&mut self) -> Option<Vec<Rect>> {
        let (id, rects) = self.replies.try_lock().ok()?.take()?;
        let expected = self.pending?;
        if id != expected {
            return None;
        }
        self.pending = None;
        Some(rects)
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
        assert_eq!(work.deadline, now + BUDGET);
        assert!(s.poll().is_none());
        work.finish(&results, vec![[0, 0, 8, 8]], work.deadline);
        assert!(s.poll().is_none());
        assert!(s.request(req, now));
        let old = requests.try_recv().unwrap();
        s.invalidate();
        assert!(s.request(req, now));
        let new = requests.try_recv().unwrap();
        old.finish(&results, vec![], now);
        assert!(s.poll().is_none());
        // Leave an obsolete answer in the slot across a UI scheduling gap.
        old.finish(&results, vec![], now);
        new.finish(&results, vec![[1, 2, 10, 20]], now);
        assert_eq!(s.poll(), Some(vec![[1, 2, 10, 20]]));
        let stopped = s.stopped.clone();
        drop(s);
        assert!(stopped.load(Ordering::Acquire));
        assert!(requests.recv().is_err());
    }
}
