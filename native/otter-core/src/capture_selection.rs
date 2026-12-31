//! Bounded selection gestures on frozen frames; retain only rectangles/current transactions, without image/history allocation.
use windows::Win32::Foundation::{POINT, RECT};

#[derive(Clone, Copy)]
enum Kind {
    New(crate::capture_drag_gesture::Gesture),
    Move,
    Resize(usize),
}
#[derive(Clone, Copy)]
struct Drag {
    point: POINT,
    before: Option<RECT>,
    kind: Kind,
}
#[derive(Clone, Copy)]
pub struct Selection {
    width: u32,
    height: u32,
    pub rect: Option<RECT>,
    drag: Option<Drag>,
}
pub fn handles(r: RECT) -> [POINT; 8] {
    let midpoint = |a: i32, b: i32| ((i64::from(a) + i64::from(b)) / 2) as i32;
    let (x, y) = (midpoint(r.left, r.right), midpoint(r.top, r.bottom));
    [
        POINT {
            x: r.left,
            y: r.top,
        },
        POINT { x, y: r.top },
        POINT {
            x: r.right,
            y: r.top,
        },
        POINT { x: r.right, y },
        POINT {
            x: r.right,
            y: r.bottom,
        },
        POINT { x, y: r.bottom },
        POINT {
            x: r.left,
            y: r.bottom,
        },
        POINT { x: r.left, y },
    ]
}

// Both rectangular and boolean gestures prefer the nearest handle. The latter
// may additionally start from a point on an edge between handles.
fn nearest_handle(r: RECT, point: POINT, tolerance: i32) -> Option<usize> {
    let radius = i64::from(tolerance);
    handles(r)
        .into_iter()
        .enumerate()
        .filter_map(|(index, p)| {
            let dx = i64::from(p.x) - i64::from(point.x);
            let dy = i64::from(p.y) - i64::from(point.y);
            if dx.abs() > radius || dy.abs() > radius {
                return None;
            }
            let d = dx * dx + dy * dy;
            (d <= radius * radius).then_some((index, d))
        })
        .min_by_key(|&(_, d)| d)
        .map(|(index, _)| index)
}

pub fn hit_outer_handle(b: [i32; 4], pt: POINT, tol: i32) -> Option<usize> {
    let r = RECT {
        left: b[0],
        top: b[1],
        right: b[2],
        bottom: b[3],
    };
    nearest_handle(r, pt, tol).or_else(|| {
        let [left, top, right, bottom] = b.map(i64::from);
        let (x, y, t) = (i64::from(pt.x), i64::from(pt.y), i64::from(tol));
        let ix = (left - t..=right + t).contains(&x);
        let iy = (top - t..=bottom + t).contains(&y);
        [
            (ix && (y - top).abs() <= t, 1),
            (iy && (x - right).abs() <= t, 3),
            (ix && (y - bottom).abs() <= t, 5),
            (iy && (x - left).abs() <= t, 7),
        ]
        .into_iter()
        .find_map(|(hit, idx)| hit.then_some(idx))
    })
}

pub fn in_box(b: [i32; 4], p: POINT) -> bool {
    p.x >= b[0] && p.x < b[2] && p.y >= b[1] && p.y < b[3]
}

impl Selection {
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            rect: None,
            drag: None,
        }
    }
    pub fn begin(&mut self, point: POINT, tolerance: i32) {
        let new = Kind::New(crate::capture_drag_gesture::Gesture::new([
            point.x, point.y,
        ]));
        let kind = self.rect.map_or(new, |rect| {
            if let Some(index) = nearest_handle(rect, point, tolerance) {
                Kind::Resize(index)
            } else if point.x > rect.left
                && point.x < rect.right
                && point.y > rect.top
                && point.y < rect.bottom
            {
                Kind::Move
            } else {
                new
            }
        });
        self.drag = Some(Drag {
            point,
            before: self.rect,
            kind,
        });
        if matches!(kind, Kind::New(_)) {
            self.rect = None;
        }
    }
    #[cfg(test)]
    pub fn update(&mut self, point: POINT) {
        self.motion(point, false, false);
    }
    pub fn motion(&mut self, point: POINT, pan: bool, square: bool) {
        let Some(drag) = self.drag else {
            return;
        };
        self.rect = match drag.kind {
            Kind::New(mut g) => {
                let rect = g.update(
                    [point.x, point.y],
                    [self.width as i32, self.height as i32],
                    pan,
                    square,
                );
                self.drag = Some(Drag {
                    kind: Kind::New(g),
                    ..drag
                });
                rect.map(|[left, top, right, bottom]| RECT {
                    left,
                    top,
                    right,
                    bottom,
                })
            }
            Kind::Move => drag
                .before
                .map(|rect| self.moved(rect, point.x - drag.point.x, point.y - drag.point.y)),
            Kind::Resize(index) => drag.before.map(|mut rect| {
                // Use displacement relative to the press position; clicks within hit tolerance must not snap edges to the pointer.
                let dx = point.x - drag.point.x;
                let dy = point.y - drag.point.y;
                if matches!(index, 0 | 6 | 7) {
                    rect.left = (rect.left + dx).clamp(0, rect.right - 1);
                }
                if matches!(index, 2..=4) {
                    rect.right = (rect.right + dx).clamp(rect.left + 1, self.width as i32);
                }
                if matches!(index, 0..=2) {
                    rect.top = (rect.top + dy).clamp(0, rect.bottom - 1);
                }
                if matches!(index, 4..=6) {
                    rect.bottom = (rect.bottom + dy).clamp(rect.top + 1, self.height as i32);
                }
                rect
            }),
        };
    }
    fn moved(&self, rect: RECT, dx: i32, dy: i32) -> RECT {
        let dx = dx.clamp(-rect.left, self.width as i32 - rect.right);
        let dy = dy.clamp(-rect.top, self.height as i32 - rect.bottom);
        RECT {
            left: rect.left + dx,
            right: rect.right + dx,
            top: rect.top + dy,
            bottom: rect.bottom + dy,
        }
    }
    #[cfg(test)]
    pub fn finish(&mut self, point: POINT) {
        self.update(point);
        self.release();
    }
    pub fn release(&mut self) {
        self.drag = None;
    }
    pub fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.rect = drag.before;
        }
    }
    pub fn nudge(&mut self, dx: i32, dy: i32) {
        if self.drag.is_none() {
            self.rect = self.rect.map(|rect| self.moved(rect, dx, dy));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(x: i32, y: i32) -> POINT {
        POINT { x, y }
    }
    fn region() -> Selection {
        let mut model = Selection::new(100, 80);
        model.begin(p(20, 20), 4);
        model.finish(p(60, 60));
        model
    }
    fn bounds(model: Selection) -> (i32, i32, i32, i32) {
        let r = model.rect.unwrap();
        (r.left, r.top, r.right, r.bottom)
    }
    #[test]
    fn move_clamps_whole_rectangle_and_cancel_restores_transaction() {
        let mut model = region();
        model.begin(p(40, 40), 4);
        model.update(p(-100, 200));
        assert_eq!(bounds(model), (0, 40, 40, 80));
        model.cancel_drag();
        assert_eq!(bounds(model), (20, 20, 60, 60));
        model.nudge(100, -100);
        assert_eq!(bounds(model), (60, 0, 100, 40));
    }
    #[test]
    fn all_handles_resize_only_their_edges_and_never_invert() {
        for index in 0..8 {
            let mut model = region();
            let start = handles(model.rect.unwrap())[index];
            model.begin(start, 4);
            model.finish(p(start.x + 5, start.y + 7));
            let r = model.rect.unwrap();
            assert_eq!(r.left, if matches!(index, 0 | 6 | 7) { 25 } else { 20 });
            assert_eq!(r.right, if matches!(index, 2..=4) { 65 } else { 60 });
            assert_eq!(r.top, if matches!(index, 0..=2) { 27 } else { 20 });
            assert_eq!(r.bottom, if matches!(index, 4..=6) { 67 } else { 60 });
        }
        let mut model = region();
        model.begin(p(20, 20), 4);
        model.finish(p(100, 100));
        assert_eq!(bounds(model), (59, 59, 60, 60));
    }
    #[test]
    fn outside_drag_replaces_region_and_capture_loss_restores_old_one() {
        let mut model = region();
        model.begin(p(90, 70), 4);
        model.update(p(75, 65));
        assert_eq!(bounds(model), (75, 65, 90, 70));
        model.cancel_drag();
        assert_eq!(bounds(model), (20, 20, 60, 60));
    }
    #[test]
    fn boolean_edges_extend_handle_hits_but_not_rectangular_drag_targets() {
        let bounds = [20, 20, 60, 60];
        for (pt, expected) in [
            (p(23, 21), Some(0)),
            (p(31, 22), Some(1)),
            (p(41, 41), None),
            (p(65, 30), None),
            (p(i32::MIN, i32::MAX), None),
        ] {
            assert_eq!(hit_outer_handle(bounds, pt, 4), expected, "{pt:?}");
        }
        assert!(in_box(bounds, p(20, 20)));
        assert!(!in_box(bounds, p(60, 59)));
        let mut model = region();
        model.begin(p(31, 22), 4);
        model.finish(p(36, 27));
        assert_eq!(self::bounds(model), (25, 25, 65, 65));
    }
    #[test]
    fn clicking_near_handle_does_not_jump_edge() {
        let mut model = region();
        model.begin(p(22, 21), 6);
        model.finish(p(22, 21));
        assert_eq!(bounds(model), (20, 20, 60, 60));
    }
}
