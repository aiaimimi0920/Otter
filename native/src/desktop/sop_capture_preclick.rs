//! A single, replaceable pre-click frame. Only a confirmed click can reach PNG staging.
use super::{contains, dimensions, relative_control, Image, Notice, Scope, SopRect};
use otter_core::byte_budget::{Budget, Lease};
use otter_runtime::{
    capture_hover_session::Session, capture_uia_probe::Request,
    capture_wgc::recording::tutorial::Window,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetCursorPos, GetWindowThreadProcessId, WindowFromPoint, GA_ROOT,
};

const MAX_AGE: Duration = Duration::from_millis(250);
const QUEUED_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone)]
struct Sample {
    rect: RECT,
    image: Image,
    checked: Instant,
    hint: Option<(Request, SopRect)>,
}

pub struct Frozen {
    pub(super) image: Image,
    pub(super) rect: RECT,
    pub(super) control: Option<SopRect>,
    _queued: Lease,
}

// Snap is the only path allowed to take a new picture after admission. In particular
// a cold or stale automatic click must never silently turn into a manual Snap.
pub enum Shot {
    Before(Result<Frozen, Notice>),
    Snap,
}

struct State {
    scope: Option<Scope>,
    cancel: Arc<AtomicBool>,
    stopped: bool,
    latest: Result<Sample, Notice>,
}
impl State {
    fn current(&self, now: Instant) -> Result<&Sample, Notice> {
        let frame = self.latest.as_ref().map_err(|e| *e)?;
        if now
            .checked_duration_since(frame.checked)
            .is_some_and(|age| age <= MAX_AGE)
        {
            Ok(frame)
        } else {
            Err(Notice::Warmup)
        }
    }
}
pub struct Feed {
    state: Mutex<State>,
    wake: Condvar,
    queued: Arc<Budget>,
}
impl Feed {
    pub fn new(scope: Scope) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                scope: Some(scope),
                cancel: Default::default(),
                stopped: false,
                latest: Err(Notice::Warmup),
            }),
            wake: Condvar::new(),
            queued: Budget::new(QUEUED_BYTES),
        })
    }

    pub fn select(&self, scope: Option<Scope>) {
        let mut state = self.state.lock().unwrap();
        state.cancel.store(true, Ordering::Release);
        state.cancel = Default::default();
        state.scope = scope;
        state.latest = Err(Notice::Warmup);
        self.wake.notify_one();
    }

    pub fn stop(&self) {
        let mut state = self.state.lock().unwrap();
        state.stopped = true;
        state.cancel.store(true, Ordering::Release);
        state.latest = Err(Notice::Warmup);
        self.wake.notify_one();
    }

    pub fn unavailable(&self) -> Option<Notice> {
        self.state.lock().unwrap().current(Instant::now()).err()
    }

    // The low-level hook has not forwarded button-down yet. Share immutable pixel storage;
    // no waiting for a provider, D3D readback, encoding or copying a screen-sized buffer.
    pub fn freeze(&self, scope: &Scope, pt: POINT, hwnd: HWND, pid: u32) -> Result<Frozen, Notice> {
        let frame = {
            let state = self.state.try_lock().map_err(|_| Notice::Busy)?;
            state.current(Instant::now())?.clone()
        };
        if !contains(frame.rect, pt)
            || !scope.accepts(hwnd, pt)
            || scope.bounds() != Some(frame.rect)
            || matches!(scope, Scope::Window(target) if target.process_id() != pid)
        {
            return Err(Notice::Target);
        }
        let control = frame.hint.and_then(|(hit, rect)| {
            (hit.hwnd == hwnd.0 as usize && hit.pid == pid).then_some(rect)
        });
        let lease = self
            .queued
            .reserve(frame.image.pixels.len())
            .ok_or(Notice::Busy)?;
        Ok(Frozen {
            image: frame.image,
            rect: frame.rect,
            control,
            _queued: lease,
        })
    }

    pub fn run(&self) {
        loop {
            let (scope, cancel) = {
                let state = self
                    .wake
                    .wait_while(self.state.lock().unwrap(), |s| {
                        !s.stopped && s.scope.is_none()
                    })
                    .unwrap();
                if state.stopped {
                    return;
                }
                (state.scope.clone().unwrap(), state.cancel.clone())
            };
            // The camera, UIA worker and WGC apartment all die on this thread before
            // pausing or starting a different scope (even when its bounds are identical).
            let mut camera = Camera::default();
            while !cancel.load(Ordering::Acquire) {
                let start = Instant::now();
                let next = camera.sample(&scope, &cancel, start);
                let cadence = match &next {
                    Ok(frame) if frame.image.pixels.len() > 16 * 1024 * 1024 => 80,
                    Ok(_) => 50,
                    Err(Notice::Warmup) => 16,
                    Err(_) => {
                        camera = Camera::default();
                        250
                    }
                };
                if !self.publish(&cancel, next) {
                    break;
                }
                let delay = Duration::from_millis(cadence)
                    .saturating_sub(start.elapsed())
                    .max(Duration::from_millis(5));
                let _wait = self
                    .wake
                    .wait_timeout_while(self.state.lock().unwrap(), delay, |_| {
                        !cancel.load(Ordering::Acquire)
                    })
                    .unwrap();
            }
        }
    }

    fn publish(&self, cancel: &AtomicBool, next: Result<Sample, Notice>) -> bool {
        let mut state = self.state.lock().unwrap();
        if cancel.load(Ordering::Acquire) {
            return false;
        }
        let old = std::mem::replace(&mut state.latest, next);
        drop(state);
        drop(old);
        true
    }

    #[cfg(test)]
    pub fn seed(&self, rect: RECT, image: Image) {
        let cancel = self.state.lock().unwrap().cancel.clone();
        assert!(self.publish(
            &cancel,
            Ok(Sample {
                rect,
                image,
                checked: Instant::now(),
                hint: None
            })
        ));
    }
}

#[derive(Default)]
struct Camera {
    window: Option<(RECT, Window, Instant)>,
    still: Option<Image>,
    hover: Hover,
}
impl Camera {
    fn sample(
        &mut self,
        scope: &Scope,
        cancel: &AtomicBool,
        start: Instant,
    ) -> Result<Sample, Notice> {
        let rect = scope.bounds().ok_or(Notice::Target)?;
        let size = dimensions(rect).ok_or(Notice::Target)?;
        let image = match scope {
            Scope::Region(_) => super::read_pixels(scope, rect, size, cancel)?,
            Scope::Window(target) => {
                if self
                    .window
                    .as_ref()
                    .is_none_or(|(prev, _, _)| *prev != rect)
                {
                    self.window = None;
                    self.still = None;
                    self.window = Some((
                        rect,
                        Window::open(target).map_err(|_| Notice::Target)?,
                        start,
                    ));
                }
                let (_, stream, opened) = self.window.as_mut().unwrap();
                if let Some(f) = stream.poll(rect, cancel).map_err(|_| Notice::Target)? {
                    self.still = Some(Image {
                        width: f.width,
                        height: f.height,
                        pixels: f.pixels,
                    });
                }
                // WGC does not send another frame for a static window. Only renew after
                // an empty, healthy poll; a closed or resized pool invalidates the image.
                self.still
                    .clone()
                    .ok_or(if opened.elapsed() < Duration::from_secs(1) {
                        Notice::Warmup
                    } else {
                        Notice::Target
                    })?
            }
        };
        if (image.width, image.height) != size
            || scope.bounds() != Some(rect)
            || cancel.load(Ordering::Acquire)
        {
            return Err(Notice::Target);
        }
        let hint = self.hover.sample(scope, rect);
        Ok(Sample {
            rect,
            image,
            checked: start,
            hint,
        })
    }
}

// Geometry is also obtained before navigation. Never ask the destination page
// which control used to be at this point. Missing hints do not block capture.
#[derive(Default)]
struct Hover {
    session: Option<Session>,
    pending: Option<(Request, Instant)>,
    hit: Option<(Request, SopRect, Instant, RECT)>,
}
impl Hover {
    fn sample(&mut self, scope: &Scope, rect: RECT) -> Option<(Request, SopRect)> {
        let mut pt = POINT::default();
        let mut pid = 0;
        let hwnd = unsafe {
            GetCursorPos(&mut pt).ok()?;
            if !contains(rect, pt) {
                return None;
            }
            let hwnd = GetAncestor(WindowFromPoint(pt), GA_ROOT);
            if !scope.accepts(hwnd, pt) || GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 {
                return None;
            }
            hwnd
        };
        let req = Request {
            hwnd: hwnd.0 as usize,
            pid,
            point: [pt.x, pt.y],
        };
        if self.session.is_none() {
            self.session = Session::start();
        }
        let session = self.session.as_mut()?;
        let now = Instant::now();
        if let Some(rects) = session.poll() {
            if let Some((last, _)) = self.pending {
                self.hit = relative_control(&rects, rect).map(|r| (last, r, now, rect));
            }
        }
        let result = self.hit.filter(|(q, r, t, bounds)| {
            *bounds == rect
                && q.hwnd == req.hwnd
                && q.pid == req.pid
                && t.elapsed() < MAX_AGE
                && (r.x..r.right()).contains(&pt.x.abs_diff(rect.left))
                && (r.y..r.bottom()).contains(&pt.y.abs_diff(rect.top))
        });
        if result.is_none()
            && self.pending.is_none_or(|(q, t)| {
                q != req || t.elapsed() >= otter_runtime::capture_hover_session::REFINEMENT_LIMIT
            })
            && session.request(req, now)
        {
            self.pending = Some((req, now));
        }
        result.map(|(q, r, _, _)| (q, r))
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
mod tests {
    use super::*;

    #[test]
    fn sop_preclick_fences_time_scope_and_pending_bytes() {
        let rect = RECT {
            left: -50,
            top: 0,
            right: -40,
            bottom: 10,
        };
        let scope = Scope::Region(rect);
        let feed = Feed::new(scope.clone());
        let image = Image {
            width: 10,
            height: 10,
            pixels: vec![255u8; 400].into(),
        };
        feed.seed(rect, image.clone());
        let (old, sample) = {
            let state = feed.state.lock().unwrap();
            let sample = state.latest.as_ref().unwrap();
            let end = sample.checked + MAX_AGE;
            assert!(state.current(end).is_ok());
            for t in [
                end + Duration::from_millis(1),
                sample.checked - Duration::from_millis(1),
            ] {
                assert!(matches!(state.current(t), Err(Notice::Warmup)));
            }
            (state.cancel.clone(), sample.clone())
        };
        feed.select(None);
        feed.select(Some(scope.clone()));
        assert!(!feed.publish(&old, Ok(sample)));
        assert_eq!(feed.unavailable(), Some(Notice::Warmup));
        feed.seed(rect, image);
        let freeze = || feed.freeze(&scope, POINT { x: -49, y: 4 }, HWND::default(), 1);
        let full = feed.queued.reserve(QUEUED_BYTES).unwrap();
        assert!(matches!(freeze(), Err(Notice::Busy)));
        drop(full);
        let frozen = freeze().unwrap();
        assert_eq!(feed.queued.used(), 400);
        feed.stop();
        assert!(matches!(freeze(), Err(Notice::Warmup)));
        drop(frozen);
        assert_eq!(feed.queued.used(), 0);
    }
}
