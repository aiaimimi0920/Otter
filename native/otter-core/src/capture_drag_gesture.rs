//! New-region drag, expressed in physical coordinates relative to the selector.
//! Keep pointer and active corner separate: clamped panning must not build
//! up overshoot or jump back to the pointer when Space is released.
#[derive(Clone, Copy)]
pub struct Gesture {
    anchor: [i32; 2],
    corner: [i32; 2],
    raw: [i32; 2],
    pointer: [i32; 2],
}

impl Gesture {
    pub fn new(point: [i32; 2]) -> Self {
        Self {
            anchor: point,
            corner: point,
            raw: point,
            pointer: point,
        }
    }

    pub fn update(
        &mut self,
        point: [i32; 2],
        limit: [i32; 2],
        pan: bool,
        square: bool,
    ) -> Option<[i32; 4]> {
        for i in 0..2 {
            self.anchor[i] = self.anchor[i].clamp(0, limit[i]);
            let delta = point[i].saturating_sub(self.pointer[i]);
            if pan {
                let lo = self.anchor[i].min(self.corner[i]).max(0);
                let hi = self.anchor[i].max(self.corner[i]).min(limit[i]);
                let shift = delta.clamp(-lo, limit[i] - hi);
                self.anchor[i] += shift;
                self.corner[i] = self.corner[i].clamp(0, limit[i]) + shift;
                self.raw[i] = self.corner[i];
            } else {
                self.raw[i] = self.raw[i].saturating_add(delta);
                self.corner[i] = self.raw[i].clamp(0, limit[i]);
            }
        }
        self.pointer = point;
        if square && !pan {
            let dir = [0, 1].map(|i| if self.raw[i] < self.anchor[i] { -1 } else { 1 });
            let room = [0, 1].map(|i| {
                if dir[i] < 0 {
                    self.anchor[i]
                } else {
                    limit[i] - self.anchor[i]
                }
            });
            let side = (self.corner[0] - self.anchor[0])
                .abs()
                .max((self.corner[1] - self.anchor[1]).abs())
                .min(room[0])
                .min(room[1]);
            self.corner = [0, 1].map(|i| self.anchor[i] + dir[i] * side);
        }
        let [ax, ay] = self.anchor;
        let [bx, by] = self.corner;
        (ax != bx && ay != by).then_some([ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)])
    }
}

/// `bounds` are half-open virtual desktop coordinates (the origin may be negative).
pub fn cursor_step(point: [i32; 2], bounds: [i32; 4], key: u16, shift: bool) -> Option<[i32; 2]> {
    let step = if shift { 10 } else { 1 };
    let [dx, dy] = match key {
        0x25 => [-step, 0],
        0x26 => [0, -step],
        0x27 => [step, 0],
        0x28 => [0, step],
        _ => return None,
    };
    if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] {
        return None;
    }
    Some([
        point[0].saturating_add(dx).clamp(bounds[0], bounds[2] - 1),
        point[1].saturating_add(dy).clamp(bounds[1], bounds[3] - 1),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn square_quadrants_and_pan_preserve_geometry_across_edges() {
        for (point, expected) in [
            ([80, 55], [50, 50, 80, 80]),
            ([20, 55], [20, 50, 50, 80]),
            ([80, 45], [50, 20, 80, 50]),
            ([20, 45], [20, 20, 50, 50]),
            ([120, 110], [50, 50, 85, 85]),
        ] {
            let mut g = Gesture::new([50, 50]);
            assert_eq!(
                g.update(point, [100, 85], false, true),
                Some(expected),
                "{point:?}"
            );
        }
        let mut g = Gesture::new([15, 30]);
        for (pointer, pan, expected) in [
            ([45, 40], false, [15, 30, 45, 40]),
            ([150, -20], true, [70, 0, 100, 10]),
            ([145, -15], true, [65, 5, 95, 15]),
            ([145, -15], false, [65, 5, 95, 15]),
            ([140, -10], false, [65, 5, 90, 20]),
            ([130, 0], true, [55, 15, 80, 30]),
        ] {
            assert_eq!(
                g.update(pointer, [100, 80], pan, false),
                Some(expected),
                "{pointer:?}"
            );
        }
    }
    #[test]
    fn cursor_steps_use_half_open_signed_bounds() {
        let bounds = [-200, -100, 100, 250];
        assert_eq!(
            cursor_step([-199, -95], bounds, 0x25, true),
            Some([-200, -95])
        );
        assert_eq!(cursor_step([50, 0], bounds, 0x27, false), Some([51, 0]));
        assert_eq!(cursor_step([98, 0], bounds, 0x27, true), Some([99, 0]));
        assert_eq!(cursor_step([0, 0], bounds, 0x26, true), Some([0, -10]));
        assert_eq!(cursor_step([99, 230], bounds, 0x28, true), Some([99, 240]));
        assert_eq!(cursor_step([99, 248], bounds, 0x28, true), Some([99, 249]));
        assert_eq!(cursor_step([0, 0], bounds, 0x41, false), None);
        assert_eq!(cursor_step([0, 0], [0, 0, 0, 1], 0x27, false), None);
    }
}
