//! Realtime selector adapter. Keep the cached EnumWindows hit on screen while
//! the geometry child warms up or times out. Only a stable, current hit can replace it.
use super::*;
use crate::{
    capture_hover_session::{Session, StartError, REFINEMENT_LIMIT},
    capture_uia_probe::Request,
    rect_hierarchy::{hit, Hierarchy, Rect},
};
use std::time::{Duration, Instant};
type Candidate = crate::desktop::capture_windows::Candidate;
const TIMER: usize = 0x3c21;
const REFINE_TICK_MS: u32 = 10;
const SLOT_RETRY_MS: u32 = 125;
type Start = fn() -> std::result::Result<Session, StartError>;
fn array(r: RECT) -> Rect {
    [r.left, r.top, r.right, r.bottom]
}
fn local(r: Rect, origin: POINT) -> Option<RECT> {
    Some(RECT {
        left: r[0].checked_sub(origin.x)?,
        top: r[1].checked_sub(origin.y)?,
        right: r[2].checked_sub(origin.x)?,
        bottom: r[3].checked_sub(origin.y)?,
    })
}
pub(super) struct Hover {
    candidates: Vec<Candidate>,
    session: std::result::Result<Session, StartError>,
    start: Start,
    point: Option<POINT>,
    request: Option<(Request, Rect)>,
    hierarchy: Option<Hierarchy>,
    owner: Option<usize>,
    since: Instant,
    submitted: Option<Instant>,
}
impl Hover {
    pub fn new(candidates: Vec<Candidate>) -> Self {
        Self::with_start(candidates, Session::try_start)
    }
    fn with_start(candidates: Vec<Candidate>, start: Start) -> Self {
        Self {
            session: if candidates.is_empty() {
                Err(StartError::Unavailable)
            } else {
                start()
            },
            start,
            candidates,
            point: None,
            request: None,
            hierarchy: None,
            owner: None,
            since: Instant::now(),
            submitted: None,
        }
    }
    pub fn point(&self) -> Option<POINT> {
        self.point
    }
    pub fn recognizes(&self, point: POINT, origin: POINT, fallback: Option<RECT>) -> bool {
        let Some([x, y]) = point
            .x
            .checked_add(origin.x)
            .zip(point.y.checked_add(origin.y))
            .map(|(x, y)| [x, y])
        else {
            return false;
        };
        self.hierarchy
            .as_ref()
            .is_some_and(|tree| local(tree.root(), origin) == fallback && tree.recognizes([x, y]))
    }
    fn clear(&mut self) {
        if let Ok(s) = &mut self.session {
            s.invalidate()
        }
        self.request = None;
        self.point = None;
        self.hierarchy = None;
        self.owner = None;
        self.submitted = None;
    }
    fn interval(&self) -> u32 {
        if matches!(self.session, Err(StartError::Busy)) {
            SLOT_RETRY_MS
        } else {
            REFINE_TICK_MS
        }
    }
    fn update(&mut self, now: Instant) -> Option<Rect> {
        let (req, root) = self.request?;
        if matches!(self.session, Err(StartError::Busy)) {
            // A stable point needs no new mouse move to acquire the retired owner's slot.
            // Start the bounded warm-up window only when this selector actually owns it.
            self.session = (self.start)();
            match self.session {
                Ok(_) => self.since = now,
                Err(StartError::Busy) => return None,
                Err(StartError::Unavailable) => self.request = None,
            }
        }
        let s = self.session.as_mut().ok()?;
        if let Some(rects) = s.poll() {
            self.request = None;
            let next = Hierarchy::new(root, req.point, &rects);
            if self.hierarchy.as_ref().is_none_or(|old| {
                old.root() == root
                    && next
                        .as_ref()
                        .is_some_and(|tree| tree.refines(old.selected()))
            }) {
                self.hierarchy = next;
                self.owner = self.hierarchy.is_some().then_some(req.hwnd);
            }
            return self.hierarchy.as_ref().map(Hierarchy::selected);
        }
        if let Some(start) = self.submitted {
            if now.duration_since(start) >= REFINEMENT_LIMIT {
                self.request = None;
                s.invalidate()
            }
        } else if now.duration_since(self.since) > Duration::from_secs(2) {
            self.request = None;
        } else if now.duration_since(self.since) >= Duration::from_millis(20) && s.request(req, now)
        {
            self.submitted = Some(now);
        }
        None
    }
}
pub(super) unsafe fn stop(h: HWND, state: &Selection) {
    let _ = KillTimer(Some(h), TIMER);
    state.element.borrow_mut().clear();
}
pub(super) unsafe fn moved(h: HWND, state: &Selection, p: POINT) {
    let _ = KillTimer(Some(h), TIMER);
    let mut e = state.element.borrow_mut();
    let previous = e.hierarchy.take();
    let previous_owner = e.owner.take();
    e.clear();
    let (Some(x), Some(y)) = (
        p.x.checked_add(state.origin.x),
        p.y.checked_add(state.origin.y),
    ) else {
        return;
    };
    let fallback = state.hover.get();
    let candidate = e
        .candidates
        .iter()
        .find(|c| hit(array(c.0), [x, y]))
        .copied();
    e.point = Some(p);
    e.hierarchy = previous.and_then(|mut t| {
        (fallback == local(t.root(), state.origin)
            && previous_owner
                .is_none_or(|owner| candidate.is_some_and(|(_, hwnd, _)| hwnd == owner))
            && t.retain_at([x, y]))
        .then_some(t)
    });
    if let Some(selected) = e.hierarchy.as_ref().map(Hierarchy::selected) {
        e.owner = previous_owner;
        state.hover.set(local(selected, state.origin));
    }
    if matches!(e.session, Err(StartError::Unavailable)) {
        return;
    }
    let Some((r, hwnd, pid)) = candidate else {
        return;
    };
    let Some(fallback) = fallback else {
        return;
    };
    let Some(local_root) = local(array(r), state.origin) else {
        return;
    };
    // Partially offscreen windows use the clipped selector root, not an
    // unbounded provider rectangle outside the actual selectable desktop.
    let mut clipped = RECT::default();
    if !windows::Win32::Graphics::Gdi::IntersectRect(&mut clipped, &local_root, &fallback).as_bool()
        || clipped != fallback
    {
        return;
    }
    let Ok(root) = crate::desktop::capture_crop::screen_rectangle(state.origin, fallback) else {
        return;
    };
    e.point = Some(p);
    e.since = Instant::now();
    e.request = Some((
        Request {
            hwnd,
            pid,
            point: [x, y],
        },
        array(root),
    ));
    SetTimer(Some(h), TIMER, e.interval(), None);
}
pub(super) unsafe fn dispatch(h: HWND, state: &Selection, msg: u32, wp: WPARAM) -> bool {
    let tick = msg == WM_TIMER && wp.0 == TIMER;
    if !tick && msg != WM_MOUSEWHEEL {
        return false;
    }
    if state.adjusting.get() || state.press.get().is_some() || state.model.get().rect.is_some() {
        if tick {
            stop(h, state)
        }
        return tick;
    }
    let mut e = state.element.borrow_mut();
    let rect = if tick {
        let interval = e.interval();
        let rect = e.update(Instant::now());
        if e.request.is_none() {
            let _ = KillTimer(Some(h), TIMER);
        } else if e.interval() != interval {
            SetTimer(Some(h), TIMER, e.interval(), None);
        }
        rect
    } else {
        let selected = e
            .hierarchy
            .as_mut()
            .map(|tree| tree.wheel((wp.0 >> 16) as i16));
        // A probe started by the preceding motion must not undo the user's
        // explicit wheel selection while the pointer remains stationary.
        if selected.is_some() && e.request.take().is_some() {
            if let Ok(session) = &mut e.session {
                session.invalidate();
            }
            e.submitted = None;
            let _ = KillTimer(Some(h), TIMER);
        }
        selected
    };
    drop(e);
    if let Some(r) = rect.and_then(|r| local(r, state.origin)) {
        let old = state.hover.replace(Some(r));
        if old != Some(r) {
            state.redraw_change(old, Some(r))
        }
        true
    } else {
        tick
    }
}
#[cfg(test)]
#[path = "capture_element_provider_tests.rs"]
mod provider_tests;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn realtime_wheel_then_click_commits_the_displayed_level() {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(exercise_wheel);
    }
    fn exercise_wheel() {
        let root = RECT {
            left: -100,
            top: -20,
            right: 100,
            bottom: 100,
        };
        let leaf = [-96, -16, -80, 0];
        let parent = [-100, -20, -50, 30];
        let result = select_with(root, vec![root], false, |h| unsafe {
            let p = POINT { x: 8, y: 8 };
            let lp = LPARAM(8 | (8 << 16));
            SendMessageW(h, WM_MOUSEMOVE, None, Some(lp));
            let state = &*(GetWindowLongPtrW(h, GWLP_USERDATA) as *const Selection);
            {
                let mut e = state.element.borrow_mut();
                e.point = Some(p);
                e.hierarchy = Hierarchy::new(array(root), [-92, -12], &[leaf, parent]);
            }
            SendMessageW(h, WM_MOUSEMOVE, None, Some(LPARAM(9 | (8 << 16))));
            assert_eq!(
                state.hover.get(),
                local(leaf, state.origin),
                "a one-pixel jitter cannot publish the root while waiting"
            );
            state.element.borrow_mut().request = Some((
                Request {
                    hwnd: 1,
                    pid: 1,
                    point: [-91, -12],
                },
                array(root),
            ));
            SendMessageW(h, WM_MOUSEWHEEL, Some(WPARAM(120 << 16)), None);
            assert_eq!(state.hover.get(), local(parent, state.origin));
            assert!(
                state.element.borrow().request.is_none(),
                "late refinement must not undo wheel selection"
            );
            SendMessageW(
                h,
                WM_MOUSEWHEEL,
                Some(WPARAM(((-120i16) as u16 as usize) << 16)),
                None,
            );
            assert_eq!(state.hover.get(), local(leaf, state.origin));
            SendMessageW(h, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(lp));
            SendMessageW(h, WM_LBUTTONUP, None, Some(lp));
        })
        .unwrap()
        .unwrap();
        assert_eq!(array(result), leaf);
        let pixels: Vec<u8> = (0..120u8)
            .flat_map(|y| (0..200u8).flat_map(move |x| [x, y, 17, 255]))
            .collect();
        let image = Image {
            width: 200,
            height: 120,
            pixels: pixels.into(),
        };
        let crop = capture_crop::crop(
            &image,
            local(
                array(result),
                POINT {
                    x: root.left,
                    y: root.top,
                },
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!((crop.width, crop.height), (16, 16));
        for (i, p) in crop.pixels.chunks_exact(4).enumerate() {
            assert_eq!(p, &[4 + (i % 16) as u8, 4 + (i / 16) as u8, 17, 255]);
        }
    }
    #[test]
    fn overlapping_foreground_window_replaces_retained_background_control() {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(
            exercise_foreground_switch,
        );
    }
    fn exercise_foreground_switch() {
        let root = RECT {
            left: -100,
            top: -20,
            right: 200,
            bottom: 180,
        };
        let background = RECT {
            left: -90,
            top: -10,
            right: 190,
            bottom: 170,
        };
        let foreground = RECT {
            left: 10,
            top: 40,
            right: 90,
            bottom: 100,
        };
        let panel = [-70, 10, 150, 130];
        let result = select_with(root, vec![foreground, background], false, |h| unsafe {
            let bg_point = LPARAM(45 | (45 << 16));
            SendMessageW(h, WM_MOUSEMOVE, None, Some(bg_point));
            let state = &*(GetWindowLongPtrW(h, GWLP_USERDATA) as *const Selection);
            {
                let mut e = state.element.borrow_mut();
                e.candidates = vec![(foreground, 1, 100), (background, 2, 100)];
                e.owner = Some(2);
                e.hierarchy = Hierarchy::new(array(background), [-55, 25], &[panel]);
            }
            SendMessageW(h, WM_MOUSEMOVE, None, Some(LPARAM(46 | (45 << 16))));
            assert_eq!(
                state.hover.get(),
                local(panel, state.origin),
                "moving inside the same background control keeps it retained"
            );
            // Move into the foreground window sitting inside `panel` bounds.
            let fg_point = LPARAM(120 | (80 << 16));
            SendMessageW(h, WM_MOUSEMOVE, None, Some(fg_point));
            assert_eq!(
                state.hover.get(),
                local(array(foreground), state.origin),
                "entering an overlapping foreground window must drop the obscured control"
            );
            assert!(!state.element.borrow().recognizes(
                POINT { x: 120, y: 80 },
                state.origin,
                local(array(foreground), state.origin),
            ));
            SendMessageW(h, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(fg_point));
            SendMessageW(h, WM_LBUTTONUP, None, Some(fg_point));
        })
        .unwrap()
        .unwrap();
        assert_eq!(result, foreground);
    }
}
