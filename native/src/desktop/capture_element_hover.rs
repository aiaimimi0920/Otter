//! Realtime selector adapter. Keep the cached EnumWindows hit on screen while
//! the geometry child warms up or times out. Only a stable, current hit can replace it.
use super::*;
use crate::{
    capture_hover_session::{Session, REFINEMENT_LIMIT},
    capture_uia_probe::Request,
    rect_hierarchy::{hit, Hierarchy, Rect},
};
use std::time::{Duration, Instant};
type Candidate = crate::desktop::capture_windows::Candidate;
const TIMER: usize = 0x3c21;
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
    session: Option<Session>,
    point: Option<POINT>,
    request: Option<(Request, Rect)>,
    hierarchy: Option<Hierarchy>,
    since: Instant,
    submitted: Option<Instant>,
}
impl Hover {
    pub fn new(candidates: Vec<Candidate>) -> Self {
        Self {
            session: (!candidates.is_empty()).then(Session::start).flatten(),
            candidates,
            point: None,
            request: None,
            hierarchy: None,
            since: Instant::now(),
            submitted: None,
        }
    }
    pub fn point(&self) -> Option<POINT> {
        self.point
    }
    pub fn recognizes(&self, point: POINT, origin: POINT) -> bool {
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
            .is_some_and(|tree| tree.recognizes([x, y]))
    }
    fn clear(&mut self) {
        if let Some(s) = &mut self.session {
            s.invalidate()
        }
        self.request = None;
        self.point = None;
        self.hierarchy = None;
        self.submitted = None;
    }
    fn update(&mut self, now: Instant) -> Option<Rect> {
        let (req, root) = self.request?;
        let s = self.session.as_mut()?;
        if let Some(rects) = s.poll() {
            self.request = None;
            let next = Hierarchy::new(root, req.point, &rects);
            if self.hierarchy.as_ref().is_none_or(|old| {
                next.as_ref()
                    .is_some_and(|tree| tree.refines(old.selected()))
            }) {
                self.hierarchy = next;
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
    e.clear();
    let (Some(x), Some(y)) = (
        p.x.checked_add(state.origin.x),
        p.y.checked_add(state.origin.y),
    ) else {
        return;
    };
    let fallback = state.hover.get();
    e.point = Some(p);
    e.hierarchy = previous.and_then(|mut t| t.retain_at([x, y]).then_some(t));
    if let Some(tree) = &e.hierarchy {
        state.hover.set(local(tree.selected(), state.origin));
    }
    if e.session.is_none() {
        return;
    }
    let Some(&(r, hwnd, pid)) = e.candidates.iter().find(|c| hit(array(c.0), [x, y])) else {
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
    SetTimer(Some(h), TIMER, 10, None);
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
        let rect = e.update(Instant::now());
        if e.request.is_none() {
            let _ = KillTimer(Some(h), TIMER);
        }
        rect
    } else {
        e.hierarchy
            .as_mut()
            .map(|tree| tree.wheel((wp.0 >> 16) as i16))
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
            SendMessageW(h, WM_MOUSEWHEEL, Some(WPARAM(120 << 16)), None);
            assert_eq!(state.hover.get(), local(parent, state.origin));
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
}
