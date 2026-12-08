//! Kinematic dominant-axis detector and permanent lock for StripCut / StripInsert gestures.
//! Integrates per-axis cumulative path length and active acceleration/velocity impulse in screen DIPs,
//! permanently locking the gesture axis once confirmation thresholds are met.
use crate::{raster_strip::Axis, viewport::Point};

const NOISE_FLOOR_DIP: f32 = 0.35;
const ACTIVATE_PHYSICAL_PX: f32 = 4.0;
const FAST_LOCK_PATH_DIP: f32 = 9.0;
const FAST_LOCK_ACCEL_IMPULSE: f32 = 0.32;
const FAST_LOCK_RATIO: f32 = 1.65;
const PATH_LOCK_DIP: f32 = 13.0;
const PATH_LOCK_RATIO: f32 = 1.55;
const LONG_LOCK_TOTAL_DIP: f32 = 26.0;
const LONG_LOCK_RATIO: f32 = 1.25;
const VELOCITY_GAIN: f32 = 2.0;
const ACCEL_GAIN: f32 = 4.5;

#[derive(Clone, Copy, Debug)]
pub struct StripAxisTracker {
    start: Point,
    anchor: Point,
    last_end: Point,
    last_time_ms: Option<f64>,
    has_velocity: bool,
    vel: (f32, f32),
    path: (f32, f32),
    accel_impulse: (f32, f32),
    energy: (f32, f32),
    activated: bool,
    locked: Option<Axis>,
}

impl StripAxisTracker {
    pub fn new(start_dip: Point, time_ms: Option<f64>) -> Self {
        Self {
            start: start_dip,
            anchor: start_dip,
            last_end: start_dip,
            last_time_ms: time_ms.filter(|t| t.is_finite()),
            has_velocity: false,
            vel: (0.0, 0.0),
            path: (0.0, 0.0),
            accel_impulse: (0.0, 0.0),
            energy: (0.0, 0.0),
            activated: false,
            locked: None,
        }
    }

    /// Feed a pointer sample in screen DIPs (`1/96` inch) with current monitor `dpi_scale` and ms timestamp.
    pub fn sample(&mut self, screen_dip: Point, dpi_scale: f32, time_ms: Option<f64>) {
        self.last_end = screen_dip;
        let net_px =
            (screen_dip.x - self.start.x).hypot(screen_dip.y - self.start.y) * dpi_scale.max(1.0);
        if net_px >= ACTIVATE_PHYSICAL_PX {
            self.activated = true;
        }
        let (dx, dy) = (screen_dip.x - self.anchor.x, screen_dip.y - self.anchor.y);
        if dx.hypot(dy) < NOISE_FLOOR_DIP {
            return;
        }
        self.anchor = screen_dip;
        let (adx, ady) = (dx.abs(), dy.abs());
        self.path.0 += adx;
        self.path.1 += ady;

        let (mut dvx, mut dvy, mut avx, mut avy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        if let Some(t) = time_ms.filter(|t| t.is_finite()) {
            if let Some(prev_t) = self.last_time_ms {
                let dt = (t - prev_t) as f32;
                if dt > 0.0 {
                    let inv_dt = 1.0 / dt.clamp(1.0, 80.0);
                    let (ivx, ivy) = (dx * inv_dt, dy * inv_dt);
                    let (nvx, nvy) = if !self.has_velocity {
                        self.has_velocity = true;
                        (ivx, ivy)
                    } else {
                        (
                            0.55 * ivx + 0.45 * self.vel.0,
                            0.55 * ivy + 0.45 * self.vel.1,
                        )
                    };
                    dvx = (nvx.abs() - self.vel.0.abs()).max(0.0);
                    dvy = (nvy.abs() - self.vel.1.abs()).max(0.0);
                    if nvx * self.vel.0 < 0.0 {
                        dvx = dvx.max(nvx.abs());
                    }
                    if nvy * self.vel.1 < 0.0 {
                        dvy = dvy.max(nvy.abs());
                    }
                    self.vel = (nvx, nvy);
                    avx = nvx.abs();
                    avy = nvy.abs();
                }
            }
            self.last_time_ms = Some(t);
        }

        self.accel_impulse.0 += dvx;
        self.accel_impulse.1 += dvy;
        self.energy.0 += adx * (1.0 + VELOCITY_GAIN * avx + ACCEL_GAIN * dvx);
        self.energy.1 += ady * (1.0 + VELOCITY_GAIN * avy + ACCEL_GAIN * dvy);

        if self.locked.is_none() {
            self.try_lock();
        }
    }

    fn try_lock(&mut self) {
        let (y_dom, dom_p, orth_p, dom_a, dom_e, orth_e) = if self.energy.1 >= self.energy.0 {
            (
                true,
                self.path.1,
                self.path.0,
                self.accel_impulse.1,
                self.energy.1,
                self.energy.0,
            )
        } else {
            (
                false,
                self.path.0,
                self.path.1,
                self.accel_impulse.0,
                self.energy.0,
                self.energy.1,
            )
        };
        let fast = dom_p >= FAST_LOCK_PATH_DIP
            && dom_a >= FAST_LOCK_ACCEL_IMPULSE
            && dom_e >= orth_e * FAST_LOCK_RATIO;
        let path = dom_p >= PATH_LOCK_DIP
            && dom_p >= orth_p * PATH_LOCK_RATIO
            && dom_e >= orth_e * PATH_LOCK_RATIO;
        let long = (dom_p + orth_p) >= LONG_LOCK_TOTAL_DIP && dom_e >= orth_e * LONG_LOCK_RATIO;
        if fast || path || long {
            self.locked = Some(if y_dom {
                Axis::Horizontal
            } else {
                Axis::Vertical
            });
        }
    }

    pub fn is_activated(&self) -> bool {
        self.activated
    }

    pub fn locked_axis(&self) -> Option<Axis> {
        self.locked
    }

    /// Current strip axis: returns the permanently locked axis once confirmed, or the leading kinematic axis prior to lock.
    pub fn axis(&self) -> Axis {
        if let Some(axis) = self.locked {
            return axis;
        }
        if self.energy.0 > 0.0 || self.energy.1 > 0.0 {
            return if self.energy.1 >= self.energy.0 {
                Axis::Horizontal
            } else {
                Axis::Vertical
            };
        }
        if (self.last_end.y - self.start.y).abs() >= (self.last_end.x - self.start.x).abs() {
            Axis::Horizontal
        } else {
            Axis::Vertical
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    #[test]
    fn y_pull_and_pullback_near_origin_with_x_drift_stays_locked_to_horizontal_strip() {
        let mut tr = StripAxisTracker::new(pt(200.0, 100.0), Some(0.0));
        // Pull down 120 DIP along Y over 6 frames, then pull almost all the way back to y=103 while X drifts +18 DIP.
        for (i, (x, y)) in [
            (201.0, 118.0),
            (202.0, 148.0),
            (204.0, 190.0),
            (206.0, 220.0),
            (212.0, 140.0),
            (218.0, 103.0),
        ]
        .into_iter()
        .enumerate()
        {
            tr.sample(pt(x, y), 1.0, Some((i as f64 + 1.0) * 8.0));
        }
        assert!(tr.is_activated());
        assert_eq!(tr.locked_axis(), Some(Axis::Horizontal));
        assert_eq!(tr.axis(), Axis::Horizontal);
    }

    #[test]
    fn slow_x_click_nudge_then_fast_y_acceleration_locks_y_and_never_unlocks() {
        let mut tr = StripAxisTracker::new(pt(100.0, 100.0), Some(0.0));
        // Slow unintentional X drift of 5 DIP during mouse button press (60 ms).
        tr.sample(pt(102.5, 100.2), 1.0, Some(30.0));
        tr.sample(pt(105.0, 100.5), 1.0, Some(60.0));
        assert_eq!(tr.locked_axis(), None);
        // Fast downward Y power stroke (+5 DIP in 6ms, then +6 DIP in 6ms -> strong positive acceleration).
        tr.sample(pt(105.3, 105.5), 1.0, Some(66.0));
        tr.sample(pt(105.6, 111.5), 1.0, Some(72.0));
        assert_eq!(tr.locked_axis(), Some(Axis::Horizontal));
        // Even a huge subsequent X movement cannot switch the locked axis mid-gesture.
        tr.sample(pt(240.0, 102.0), 1.0, Some(120.0));
        assert_eq!(tr.axis(), Axis::Horizontal);
    }

    #[test]
    fn x_power_stroke_locks_vertical_strip_and_micro_jitter_stays_inactive() {
        let mut tiny = StripAxisTracker::new(pt(50.0, 50.0), Some(0.0));
        tiny.sample(pt(50.0, 52.0), 1.0, Some(8.0));
        assert!(!tiny.is_activated());

        let mut tr = StripAxisTracker::new(pt(50.0, 50.0), Some(0.0));
        tr.sample(pt(58.0, 51.0), 1.0, Some(8.0));
        tr.sample(pt(70.0, 52.0), 1.0, Some(14.0));
        assert!(tr.is_activated());
        assert_eq!(tr.locked_axis(), Some(Axis::Vertical));
        tr.sample(pt(52.0, 95.0), 1.0, Some(80.0));
        assert_eq!(tr.axis(), Axis::Vertical);
    }
}
