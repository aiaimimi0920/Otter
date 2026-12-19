//! One reader per enabled pin, at most one frame in flight, no catch-up work.
//! Samples are private and short-lived: only a pulse crosses back to the UI.
use super::*;
use crate::{capture_color::SdrFrame, live_frames::Frame, live_texture::readback};
use otter_core::channel::{sync_channel, SyncSender};
use std::{
    os::windows::io::{AsHandle, BorrowedHandle},
    thread::{Builder, JoinHandle},
};

const COOLDOWN: Duration = Duration::from_secs(10);

fn matches_colour(trigger: Trigger, p: &[u8]) -> bool {
    let (main, other) = match trigger {
        Trigger::Red => (p[2], p[1]),
        Trigger::Green => (p[1], p[2]),
        Trigger::Change => return false,
    };
    p[3] >= 180 && main >= 140 && main.saturating_sub(other.max(p[0])) >= 60
}

fn triggered(rule: Trigger, before: &[u8], after: &[u8]) -> bool {
    let count = after.len() / 4;
    if count == 0 || before.len() != after.len() {
        return false;
    }
    if rule == Trigger::Change {
        let changed = before
            .chunks_exact(4)
            .zip(after.chunks_exact(4))
            .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) >= 48))
            .count();
        return changed * 100 >= count * 8;
    }
    // Trigger only on crossing into the colour band; a moving red icon is not
    // a new alarm if the same colour was already present in the previous grid.
    let marked = |bytes: &[u8]| {
        bytes
            .chunks_exact(4)
            .filter(|p| matches_colour(rule, p))
            .count()
            * 100
            >= count * 3
    };
    !marked(before) && marked(after)
}

#[derive(Default)]
pub(super) struct Detector {
    previous: Option<([u32; 2], SdrFrame)>,
    notified: Option<Instant>,
}
impl Detector {
    pub(super) fn observe(
        &mut self,
        rule: Trigger,
        size: [u32; 2],
        image: SdrFrame,
        now: Instant,
    ) -> bool {
        let fire = self.previous.as_ref().is_some_and(|(dims, old)| {
            *dims == size
                && self
                    .notified
                    .is_none_or(|t| now.duration_since(t) >= COOLDOWN)
                && triggered(rule, &old.pixels, &image.pixels)
        });
        self.previous = Some((size, image));
        if fire {
            self.notified = Some(now);
        }
        fire
    }
}

#[derive(Default)]
struct Feedback {
    busy: AtomicBool,
    changed: AtomicBool,
}

struct Job {
    tx: Option<SyncSender<Arc<Frame<Texture>>>>,
    thread: JoinHandle<std::result::Result<(), readback::Error>>,
    cancel: Arc<AtomicBool>,
    feedback: Arc<Feedback>,
}
impl Job {
    fn start(rule: Trigger, centre: bool) -> std::io::Result<Self> {
        let (tx, rx) = sync_channel::<Arc<Frame<Texture>>>(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let feedback = Arc::new(Feedback::default());
        let (stop, output) = (cancel.clone(), feedback.clone());
        let thread = Builder::new().name("live-alert".into()).spawn(move || {
            let mut reader = readback::Scratch::default();
            let mut detector = Detector::default();
            while let Ok(frame) = rx.recv() {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let size = [frame.resource.width, frame.resource.height];
                let image = reader.sample_grid(frame, centre, &stop)?;
                if detector.observe(rule, size, image, Instant::now()) {
                    output.changed.store(true, Ordering::Release);
                }
                output.busy.store(false, Ordering::Release);
            }
            Ok(())
        })?;
        Ok(Self {
            tx: Some(tx),
            thread,
            cancel,
            feedback,
        })
    }
}

#[derive(Default)]
pub(in crate::desktop::composition::live) struct Runner(Option<Job>);
impl Runner {
    pub(in crate::desktop::composition::live) fn handle(&self) -> Option<BorrowedHandle<'_>> {
        self.0.as_ref().map(|job| job.thread.as_handle())
    }
    pub(in crate::desktop::composition::live) fn cancel(&mut self) {
        if let Some(job) = &mut self.0 {
            job.cancel.store(true, Ordering::Release);
            job.tx.take();
        }
    }

    pub(in crate::desktop::composition::live) fn poll(&mut self, window: Option<&LiveWindow>) {
        let window = window.filter(|w| !w.state.closed.get());
        if let Some(w) = window {
            let c = &w.state.watch;
            if c.trigger.get().is_none() && self.0.is_none() {
                return;
            }
            if !local(&w.state) {
                c.stop(w.hwnd);
            }
            if (c.held.get() || w.state.group_hidden.get()) && c.cancel.borrow().is_some() {
                c.reset(w.hwnd);
            }
        } else {
            self.cancel();
        }
        if let Some(job) = &mut self.0 {
            let stopped = job.cancel.load(Ordering::Acquire);
            if stopped {
                job.tx.take();
            }
            if job.thread.is_finished() {
                let result = self.0.take().unwrap().thread.join();
                if !stopped || result.is_err() {
                    eprintln!("native-live-alert: reader exited: {result:?}");
                    if !stopped {
                        if let Some(w) = window {
                            w.state.watch.fail(w.hwnd);
                        }
                    }
                }
            } else if stopped {
                return;
            }
        }
        let Some(w) = window else {
            return;
        };
        let c = &w.state.watch;
        let Some(rule) = c.trigger.get() else {
            return;
        };
        let now = Instant::now();
        if let Some(job) = &self.0 {
            if job.feedback.changed.swap(false, Ordering::AcqRel)
                && !c.held.get()
                && !w.state.group_hidden.get()
            {
                w.start_pulse(now);
            }
            if job.feedback.busy.load(Ordering::Acquire) {
                return;
            }
        }
        if c.trigger.get().is_none()
            || c.held.get()
            || w.state.group_hidden.get()
            || !c.due.get()
            || !c.sample_due(now)
        {
            return;
        }
        let Some(frame) = c.source.borrow().as_ref().and_then(Observer::latest) else {
            return;
        };
        if c.last.get().is_some_and(|(seq, _)| frame.sequence <= seq) {
            return;
        }
        if self.0.is_none() {
            let job = match Job::start(rule, c.centre.get()) {
                Ok(job) => job,
                Err(error) => {
                    eprintln!("native-live-alert: start failed: {error}");
                    c.fail(w.hwnd);
                    return;
                }
            };
            c.cancel.replace(Some(job.cancel.clone()));
            self.0 = Some(job);
        }
        c.due.set(false);
        let job = self.0.as_ref().unwrap();
        job.feedback.busy.store(true, Ordering::Release);
        c.last.set(Some((frame.sequence, now)));
        if job.tx.as_ref().unwrap().try_send(frame).is_err() {
            c.fail(w.hwnd);
        }
    }
}
impl Drop for Runner {
    fn drop(&mut self) {
        // Normal close waits for completion through the session wait set. Only
        // final owner destruction may join a still-running GPU operation.
        self.cancel();
        if let Some(job) = self.0.take() {
            if job.thread.join().is_err() {
                eprintln!("native-live-alert: reader panicked");
            }
        }
    }
}
