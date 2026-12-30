//! Rapid, local reversals on either axis of a single pointer drag. Keep only
//! the last three turns: a long approach must not mask a shake at the destination.
const MIN_SWING_DIP: i64 = 18;
const MAX_SPAN_DIP: i64 = 220;
const TURN_WINDOW_MS: u32 = 520;
const REARM_MS: u32 = 380;

#[derive(Default)]
pub struct Shake {
    drag: Option<Drag>,
    fired: Option<u32>,
}
struct Drag {
    dpi: u32,
    axes: [Axis; 2],
    last_ms: u32,
    latched: bool,
}
#[derive(Clone, Copy)]
struct Point {
    xy: [i32; 2],
    ms: u32,
}
struct Axis {
    extreme: Point,
    sign: i64,
    turns: [Point; 3],
    count: usize,
}
impl Axis {
    fn new(p: Point) -> Self {
        Self {
            extreme: p,
            sign: 0,
            turns: [p; 3],
            count: 0,
        }
    }
    fn sample(&mut self, p: Point, axis: usize, dpi: u32) -> bool {
        let delta = i64::from(p.xy[axis]) - i64::from(self.extreme.xy[axis]);
        if delta == 0 {
            return false;
        }
        if delta.signum() == self.sign {
            self.extreme = p;
            return false;
        }
        if delta.abs() * 96 < MIN_SWING_DIP * i64::from(dpi) {
            return false;
        }
        let turn = std::mem::replace(&mut self.extreme, p);
        if std::mem::replace(&mut self.sign, delta.signum()) == 0 {
            return false;
        }
        self.turns.rotate_left(1);
        self.turns[2] = turn;
        self.count = (self.count + 1).min(3);
        if self.count != 3 || p.ms.wrapping_sub(self.turns[0].ms) > TURN_WINDOW_MS {
            return false;
        }
        let span = |i: usize| {
            let (mut lo, mut hi) = (p.xy[i], p.xy[i]);
            for t in self.turns {
                lo = lo.min(t.xy[i]);
                hi = hi.max(t.xy[i]);
            }
            i64::from(hi) - i64::from(lo)
        };
        // A zigzag across the screen is a move, not an in-place shake.
        let travel = span(axis);
        let drift = span(1 - axis);
        travel.max(drift) * 96 <= MAX_SPAN_DIP * i64::from(dpi) && drift <= travel * 2
    }
}
impl Shake {
    pub fn begin(&mut self, x: i32, ms: u32, dpi: u32) {
        self.begin_at([x, 0], ms, dpi);
    }
    pub fn begin_at(&mut self, xy: [i32; 2], ms: u32, dpi: u32) {
        self.drag = (dpi != 0).then(|| Drag {
            dpi,
            axes: std::array::from_fn(|_| Axis::new(Point { xy, ms })),
            last_ms: ms,
            latched: false,
        });
    }
    pub fn end(&mut self) {
        self.drag = None;
    }
    pub fn sample(&mut self, x: i32, ms: u32) -> bool {
        self.sample_at([x, 0], ms)
    }
    pub fn sample_at(&mut self, xy: [i32; 2], ms: u32) -> bool {
        let Some(d) = &mut self.drag else {
            return false;
        };
        let p = Point { xy, ms };
        let gap = ms.wrapping_sub(std::mem::replace(&mut d.last_ms, ms));
        if d.latched && gap < REARM_MS {
            return false;
        }
        if gap >= REARM_MS || self.fired.is_some_and(|t| ms.wrapping_sub(t) < REARM_MS) {
            d.axes = std::array::from_fn(|_| Axis::new(p));
            d.latched = false;
            return false;
        }
        if d.axes[0].sample(p, 0, d.dpi) || d.axes[1].sample(p, 1, d.dpi) {
            self.fired = Some(ms);
            d.latched = true;
            return true;
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hand_tremor_slow_oversized_and_two_turn_reposition_never_fire_and_clock_wrap_is_safe() {
        for (amplitude, dt) in [
            (12, 10u32),
            (17, 10),
            (221, 10),
            (565, 10),
            (100, 190),
            (100, 750),
        ] {
            let mut g = Shake::default();
            g.begin(0, 0, 96);
            for i in 1..20 {
                assert!(
                    !g.sample(if i % 2 == 1 { amplitude } else { 0 }, i * dt),
                    "amplitude={amplitude} dt={dt} must not trigger shake"
                );
            }
        }
        // Single reposition overshoot-and-correct (2 reversals / 3 legs) must never fire.
        let mut repo = Shake::default();
        repo.begin(0, 0, 96);
        for (i, x) in [(1, 90), (2, 0), (3, 90)] {
            assert!(!repo.sample(x, i * 40));
        }
        let mut g = Shake::default();
        let t = u32::MAX - 100;
        g.begin(0, t, 96);
        let hits = (1..=5)
            .filter(|i| g.sample(if i % 2 == 1 { 85 } else { 0 }, t.wrapping_add(i * 40)))
            .count();
        assert_eq!(hits, 1);
    }
    #[test]
    fn local_shake_after_long_drag_fires_once_until_release_or_pause() {
        for (dx, dy) in [(35, 0), (0, 30), (-25, 24), (59, 12)] {
            for dpi in [96, 144, 192] {
                let mut g = Shake::default();
                g.begin_at([-2000, 0], 0, dpi);
                let mut hits = 0;
                for i in 1..=24 {
                    let f = (i % 2) as i32 * dpi as i32;
                    hits += g.sample_at([100 + dx * f / 96, -60 + dy * f / 96], i * 60) as usize;
                }
                assert_eq!(hits, 1, "{dx} {dy} at {dpi} DPI");
                assert!(!g.sample_at([0, 0], 2000));
                for i in 1..=4 {
                    assert_eq!(g.sample_at([(i % 2) as i32 * 70, 0], 2000 + i * 60), i == 4);
                }
                g.end();
                assert!(!g.sample_at([0, 60], 3000));
            }
        }
        let mut g = Shake::default();
        g.begin_at([0, 0], 0, 96);
        for i in 1..=20 {
            assert!(!g.sample_at([(i % 2) as i32 * 25, i as i32 * 60], i * 40));
        }
    }
    #[test]
    fn identical_intent_at_125_and_1000_hz_cooldown_and_noise() {
        for dt in [1, 8] {
            // At 144 DPI, 20 px (< 18 DIP) rapid tremor never fires.
            let mut tremor = Shake::default();
            tremor.begin(0, 0, 144);
            for t in (0..600).step_by(dt) {
                let phase = t % 120;
                let x = if phase < 60 { phase } else { 120 - phase };
                assert!(!tremor.sample(x as i32 / 3, t));
            }
            // Deliberate 80 DIP (= 120 px at 144 DPI) shake fires once within cooldown window.
            let mut g = Shake::default();
            g.begin(0, 0, 144);
            let mut hits = 0;
            for t in (0..600).step_by(dt) {
                let phase = t % 120;
                let x = if phase < 60 {
                    phase * 2
                } else {
                    (120 - phase) * 2
                };
                hits += g.sample(x as i32, t) as usize;
            }
            assert_eq!(hits, 1);
            g.end();
            assert!(!g.sample(160, 3000));
            g.begin(0, 3000, 96);
            for x in 0..3000 {
                assert!(!g.sample(x, 3000 + x as u32));
            }
        }
    }
}
