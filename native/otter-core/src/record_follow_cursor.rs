//! Pure follow-cursor kinematics: 45% central deadzone, closed-form critically
//! damped spring (zeta=1, omega=14), settle cutoff, and multi-monitor clamping.

pub const DEADZONE_RATIO: f32 = 0.45;
pub const OMEGA: f32 = 14.0;
pub const MAX_DT_SEC: f32 = 0.050;
pub const SETTLE_POS_EPS: f32 = 0.35;
pub const SETTLE_VEL_EPS: f32 = 1.0;

#[derive(Clone, Debug, PartialEq)]
pub struct FollowCamera {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    size: [u32; 2],
    monitor: [i32; 4],
    pub locked: bool,
}

impl FollowCamera {
    pub fn new(origin: [i32; 2], size: [u32; 2], monitor: [i32; 4]) -> Self {
        let mut cam = Self {
            x: origin[0] as f32,
            y: origin[1] as f32,
            vx: 0.0,
            vy: 0.0,
            size,
            monitor,
            locked: false,
        };
        let (min_x, max_x, min_y, max_y) = cam.origin_limits();
        cam.x = cam.x.clamp(min_x, max_x);
        cam.y = cam.y.clamp(min_y, max_y);
        cam
    }

    fn origin_limits(&self) -> (f32, f32, f32, f32) {
        let [ml, mt, mr, mb] = self.monitor;
        let max_x = (mr - self.size[0] as i32).max(ml);
        let max_y = (mb - self.size[1] as i32).max(mt);
        (ml as f32, max_x as f32, mt as f32, max_y as f32)
    }

    pub fn step(&mut self, cursor: Option<(f32, f32)>, dt_sec: f32) -> [i32; 2] {
        if self.locked {
            self.vx = 0.0;
            self.vy = 0.0;
            return self.origin();
        }
        let (w, h) = (self.size[0] as f32, self.size[1] as f32);
        let margin = (1.0 - DEADZONE_RATIO) * 0.5;
        let (dz_l, dz_r) = (self.x + w * margin, self.x + w * (1.0 - margin));
        let (dz_t, dz_b) = (self.y + h * margin, self.y + h * (1.0 - margin));
        let (raw_tx, raw_ty) = if let Some((cx, cy)) = cursor {
            let tx = if cx < dz_l {
                self.x - (dz_l - cx)
            } else if cx > dz_r {
                self.x + (cx - dz_r)
            } else {
                self.x
            };
            let ty = if cy < dz_t {
                self.y - (dz_t - cy)
            } else if cy > dz_b {
                self.y + (cy - dz_b)
            } else {
                self.y
            };
            (tx, ty)
        } else {
            (self.x, self.y)
        };
        let (min_x, max_x, min_y, max_y) = self.origin_limits();
        let (tx, ty) = (raw_tx.clamp(min_x, max_x), raw_ty.clamp(min_y, max_y));
        let dt = dt_sec.clamp(0.0, MAX_DT_SEC);
        (self.x, self.vx) = step_spring(self.x, self.vx, tx, dt);
        (self.y, self.vy) = step_spring(self.y, self.vy, ty, dt);
        self.x = self.x.clamp(min_x, max_x);
        self.y = self.y.clamp(min_y, max_y);
        self.origin()
    }

    pub fn origin(&self) -> [i32; 2] {
        let [ml, mt, mr, mb] = self.monitor;
        let max_x = (mr - self.size[0] as i32).max(ml);
        let max_y = (mb - self.size[1] as i32).max(mt);
        [
            (self.x.round() as i32).clamp(ml, max_x),
            (self.y.round() as i32).clamp(mt, max_y),
        ]
    }

    pub fn rect(&self) -> [i32; 4] {
        let [left, top] = self.origin();
        [
            left,
            top,
            left + self.size[0] as i32,
            top + self.size[1] as i32,
        ]
    }

    pub fn velocity(&self) -> (f32, f32) {
        (self.vx, self.vy)
    }
}

#[inline]
fn step_spring(pos: f32, vel: f32, target: f32, dt: f32) -> (f32, f32) {
    // The target may change direction between ticks. Drop stale momentum on
    // deadzone entry or reversal, and never cross the new target.
    let delta = target - pos;
    if delta == 0.0 {
        return (pos, 0.0);
    }
    let vel = if delta * vel < 0.0 { 0.0 } else { vel };
    if (pos - target).abs() < SETTLE_POS_EPS && vel.abs() < SETTLE_VEL_EPS {
        return (target, 0.0);
    }
    let exp = (-OMEGA * dt).exp();
    let d = pos - target;
    let tmp = (vel + OMEGA * d) * dt;
    let mut next_pos = target + (d + tmp) * exp;
    let mut next_vel = (vel - OMEGA * tmp) * exp;
    if (target - next_pos) * delta <= 0.0
        || ((next_pos - target).abs() < SETTLE_POS_EPS && next_vel.abs() < SETTLE_VEL_EPS)
    {
        next_pos = target;
        next_vel = 0.0;
    }
    (next_pos, next_vel)
}

pub fn shrink_fullscreen_for_follow(
    rect: [i32; 4],
    monitor: [i32; 4],
    anchor: Option<[i32; 2]>,
) -> [i32; 4] {
    // A strip may span one whole axis and still follow on the other. Only
    // replace a true full-monitor selection with the smaller preset.
    let mw = monitor[2] - monitor[0];
    let mh = monitor[3] - monitor[1];
    if rect != monitor || mw < 64 || mh < 64 {
        return rect;
    }
    let (tw, th) = if mw > 1280 && mh > 720 {
        (1280, 720)
    } else {
        let even = |v: i32, lim: i32| (((v * 7 / 10) & !1).max(64)).min(lim);
        (even(mw, mw), even(mh, mh))
    };
    let [cx, cy] = anchor.unwrap_or([(monitor[0] + monitor[2]) / 2, (monitor[1] + monitor[3]) / 2]);
    let left = (cx - tw / 2).clamp(monitor[0], (monitor[2] - tw).max(monitor[0]));
    let top = (cy - th / 2).clamp(monitor[1], (monitor[3] - th).max(monitor[1]));
    [left, top, left + tw, top + th]
}

pub fn pack_origin(left: i32, top: i32) -> u64 {
    ((left as u32 as u64) << 32) | (top as u32 as u64)
}

pub fn unpack_origin(packed: u64) -> [i32; 2] {
    [
        (packed >> 32) as u32 as i32,
        (packed & 0xFFFF_FFFF) as u32 as i32,
    ]
}

#[cfg(test)]
mod record_follow_cursor_tests {
    use super::*;

    #[test]
    fn deadzone_produces_zero_integer_viewport_shift() {
        let mon = [0, 0, 1920, 1080];
        let mut cam = FollowCamera::new([300, 200], [800, 600], mon);
        let init = cam.rect();
        // 45% deadzone of 800x600 at (300,200): x in [520, 880], y in [365, 635].
        let mut seed = 0x1357_9BDFu32;
        for _ in 0..500 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let rx = (seed >> 16) as f32 / 65535.0;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let ry = (seed >> 16) as f32 / 65535.0;
            let cx = 300.0 + 800.0 * (0.28 + 0.44 * rx);
            let cy = 200.0 + 600.0 * (0.28 + 0.44 * ry);
            cam.step(Some((cx, cy)), 1.0 / 60.0);
            assert_eq!(cam.rect(), init);
        }
    }

    #[test]
    fn critically_damped_spring_has_zero_overshoot_and_settles_on_negative_monitor() {
        let mon = [-1920, -1080, 0, 0];
        let mut cam = FollowCamera::new([-1800, -900], [800, 600], mon);
        let mut prev_x = cam.origin()[0];
        // Cursor jumps right of deadzone; push-edge target reaches right edge of monitor (-800).
        let cursor = (-900.0, -600.0);
        for _ in 0..60 {
            let cur = cam.step(Some(cursor), 1.0 / 60.0);
            assert!(
                cur[0] >= prev_x,
                "must converge monotonically without overshoot"
            );
            assert!(cur[0] <= -800, "must clamp to negative monitor right edge");
            prev_x = cur[0];
        }
        // Freeze cursor at current position; after 250ms, velocity must settle to 0.
        let frozen_cursor = (
            cam.origin()[0] as f32 + 400.0,
            cam.origin()[1] as f32 + 300.0,
        );
        for _ in 0..15 {
            cam.step(Some(frozen_cursor), 1.0 / 60.0);
        }
        assert_eq!(cam.velocity(), (0.0, 0.0));

        // Locking freezes viewport completely regardless of cursor movement.
        cam.locked = true;
        let locked_rect = cam.rect();
        cam.step(Some((-1900.0, -1060.0)), 1.0 / 30.0);
        assert_eq!(cam.rect(), locked_rect);
    }

    #[test]
    fn fullscreen_shrink_and_packed_origin_handle_negative_coords() {
        let mon = [-1920, -1080, 0, 0];
        let shrunk = shrink_fullscreen_for_follow(mon, mon, Some([-1600, -700]));
        assert_eq!(shrunk[2] - shrunk[0], 1280);
        assert_eq!(shrunk[3] - shrunk[1], 720);
        assert!(shrunk[0] >= mon[0] && shrunk[2] <= mon[2]);

        let small_mon = [0, 0, 1024, 768];
        let small = shrink_fullscreen_for_follow(small_mon, small_mon, None);
        assert!((small[2] - small[0]) % 2 == 0 && small[2] - small[0] < 1024);

        let packed = pack_origin(-1234, -567);
        assert_eq!(unpack_origin(packed), [-1234, -567]);
    }

    #[test]
    fn follow_preserves_full_width_and_full_height_partial_selections() {
        let monitor = [-2560, -440, 0, 1000];
        for selection in [[-2560, 300, 0, 400], [-360, -440, -260, 1000]] {
            assert_eq!(
                shrink_fullscreen_for_follow(selection, monitor, Some([-1000, 100])),
                selection
            );
            let mut camera = FollowCamera::new(
                [selection[0], selection[1]],
                [
                    (selection[2] - selection[0]) as u32,
                    (selection[3] - selection[1]) as u32,
                ],
                monitor,
            );
            camera.step(Some((-20.0, 950.0)), 0.05);
            let after = camera.rect();
            assert_eq!(after[2] - after[0], selection[2] - selection[0]);
            assert_eq!(after[3] - after[1], selection[3] - selection[1]);
            assert_ne!(after, selection);
        }
    }

    #[test]
    fn entering_deadzone_discards_previous_momentum() {
        let mut cam = FollowCamera::new([400, 200], [800, 600], [0, 0, 1920, 1080]);
        let [x, y] = cam.step(Some((1700.0, 500.0)), 0.05);
        assert!(cam.velocity().0 > 0.0);
        for _ in 0..15 {
            assert_eq!(
                cam.step(Some(((x + 400) as f32, (y + 300) as f32)), 1.0 / 60.0),
                [x, y]
            );
        }
        assert_eq!(cam.velocity(), (0.0, 0.0));
    }
}
