//! Session-relative, client-local samples only. No input device or wall clock.
use std::collections::VecDeque;
pub const FADE_MS: u64 = 1800;
pub const CAPACITY: usize = 2048;
#[derive(Clone, Copy)]
pub struct Point {
    pub x: i16,
    pub y: i16,
    pub joined: bool,
    at: u64,
}
impl Point {
    pub fn opacity(self, now: u64) -> f32 {
        let age = now.saturating_sub(self.at).min(FADE_MS);
        let t = age as f32 / FADE_MS as f32;
        ((-6. * t).exp2() - 1. / 64.) * (64. / 63.)
    }
}
#[derive(Default)]
pub struct Trail {
    points: VecDeque<Point>,
    drawing: bool,
}
impl Trail {
    pub fn points(&self) -> impl Iterator<Item = Point> + '_ {
        self.points.iter().copied()
    }
    pub fn advance(&mut self, now: u64) -> bool {
        while self
            .points
            .front()
            .is_some_and(|p| now.saturating_sub(p.at) >= FADE_MS)
        {
            self.points.pop_front();
        }
        !self.points.is_empty()
    }
    pub fn begin(&mut self, x: i16, y: i16, now: u64) {
        self.drawing = true;
        self.push(x, y, now, false);
    }
    pub fn motion(&mut self, x: i16, y: i16, now: u64) {
        if self.drawing {
            self.push(x, y, now, true);
        }
    }
    fn push(&mut self, x: i16, y: i16, now: u64, joined: bool) {
        self.advance(now);
        if joined && self.points.back().is_some_and(|p| (p.x, p.y) == (x, y)) {
            return;
        }
        if self.points.len() == CAPACITY {
            self.points.pop_front();
        }
        self.points.push_back(Point {
            x,
            y,
            at: now,
            joined,
        });
    }
    pub fn lift(&mut self) {
        self.drawing = false
    }
    pub fn clear(&mut self) {
        self.points.clear();
        self.lift();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_trail_forgets_expired_points_and_never_connects_separate_drags() {
        let mut t = Trail::default();
        t.motion(7, 8, 0);
        assert!(!t.advance(0));
        t.begin(7, 8, 0);
        t.motion(7, 8, 10);
        assert_eq!(t.points().count(), 1);
        let p = t.points().next().unwrap();
        assert!((p.opacity(0) - 1.).abs() < 1e-6);
        assert!(p.opacity(900) > 0. && p.opacity(900) < 0.25);
        assert!(p.opacity(1799) > 0.);
        assert_eq!(p.opacity(1800), 0.);
        t.lift();
        t.motion(8, 9, 12);
        assert_eq!(t.points().count(), 1, "motion after lift must be ignored");
        t.begin(8, 9, 20);
        assert!(!t.points().last().unwrap().joined);
        for i in 0..4100 {
            t.motion(i, 1, 22);
        }
        assert_eq!(t.points().count(), CAPACITY);
        assert_eq!(t.points().next().unwrap().x, 4100 - CAPACITY as i16);
        assert!(t.advance(1821));
        assert!(!t.advance(1822));
        t.begin(1, 2, 2000);
        t.clear();
        t.motion(3, 4, 2001);
        assert!(!t.advance(2001));
    }
}
