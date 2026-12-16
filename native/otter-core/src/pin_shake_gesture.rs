//! Time-windowed horizontal extrema, independent of mouse report frequency.
//! Only the drag owner feeds this state; programmatic moves never arm it.

/// Minimum net horizontal travel (in 96-DPI DIPs) required before a direction change counts as a
/// deliberate shake reversal rather than hand tremor or fine window-edge alignment.
const MIN_SWING_DIP: i64 = 60;
const MAX_SWING_DIP: i64 = 560;
const MIN_REVERSALS: usize = 3;
const TURN_WINDOW_MS: u32 = 700;
const COOLDOWN_MS: u32 = 500;

#[derive(Default)]
pub struct Shake {
    drag: Option<Drag>,
    fired: Option<u32>,
}
struct Drag {
    dpi: u32,
    origin: i32,
    extreme: i32,
    time: u32,
    sign: i64,
    turns: std::collections::VecDeque<u32>,
}
impl Shake {
    pub fn begin(&mut self, x: i32, ms: u32, dpi: u32) {
        self.drag = (dpi != 0).then(|| Drag {
            dpi,
            origin: x,
            extreme: x,
            time: ms,
            sign: 0,
            turns: Default::default(),
        });
    }
    pub fn end(&mut self) {
        self.drag = None;
    }
    pub fn sample(&mut self, x: i32, ms: u32) -> bool {
        let Some(d) = &mut self.drag else {
            return false;
        };
        if self.fired.is_some_and(|t| ms.wrapping_sub(t) < COOLDOWN_MS) {
            d.origin = x;
            d.extreme = x;
            d.time = ms;
            d.sign = 0;
            d.turns.clear();
            return false;
        }
        let delta = i64::from(x) - i64::from(d.extreme);
        let meaningful = |px: i64| px.abs() * 96 >= MIN_SWING_DIP * i64::from(d.dpi);
        if d.sign == 0 {
            if meaningful(delta) {
                d.sign = delta.signum();
                d.extreme = x;
                d.time = ms;
            }
            return false;
        }
        if delta.signum() == d.sign {
            d.extreme = x;
            d.time = ms;
            return false;
        }
        if !meaningful(delta) {
            return false;
        }
        let span = i64::from(d.extreme) - i64::from(d.origin);
        if meaningful(span) && span.abs() * 96 <= MAX_SWING_DIP * i64::from(d.dpi) {
            while d
                .turns
                .front()
                .is_some_and(|&t| ms.wrapping_sub(t) > TURN_WINDOW_MS)
            {
                d.turns.pop_front();
            }
            if ms.wrapping_sub(d.time) <= TURN_WINDOW_MS {
                d.turns.push_back(d.time);
            }
        } else {
            d.turns.clear();
        }
        d.origin = d.extreme;
        d.extreme = x;
        d.sign = delta.signum();
        d.time = ms;
        if d.turns.len() >= MIN_REVERSALS && delta.abs() * 96 <= MAX_SWING_DIP * i64::from(d.dpi) {
            self.fired = Some(ms);
            d.turns.clear();
            d.sign = 0;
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
        for (amplitude, dt) in [(12, 10u32), (35, 10), (59, 10), (565, 10), (100, 750)] {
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
    fn identical_intent_at_125_and_1000_hz_cooldown_and_noise() {
        for dt in [1, 8] {
            // At 144 DPI, 60 px (= 40 DIP < 60 DIP) rapid tremor never fires.
            let mut tremor = Shake::default();
            tremor.begin(0, 0, 144);
            for t in (0..600).step_by(dt) {
                let phase = t % 120;
                let x = if phase < 60 { phase } else { 120 - phase };
                assert!(!tremor.sample(x as i32, t));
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
