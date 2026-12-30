//! Half-open world edges. A free edge keeps following the growing mosaic.
use super::PanoramicMinimap;
use crate::wave3_prefs::PanoramicCropMode;
pub type WorldRect = (i64, i64, u32, u32);
pub const MIN_TRIM_SIDE_PX: u32 = 32;
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ManualTrim {
    pub left: Option<i64>,
    pub top: Option<i64>,
    pub right: Option<i64>,
    pub bottom: Option<i64>,
}
impl ManualTrim {
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }
    pub fn apply(self, (x, y, w, h): WorldRect) -> WorldRect {
        let axis = |lo: i64, n: u32, a: Option<i64>, b: Option<i64>| {
            let hi = lo + i64::from(n);
            let min = i64::from(MIN_TRIM_SIDE_PX.min(n));
            let start = a.unwrap_or(lo).clamp(lo, hi - min);
            let end = b.unwrap_or(hi).clamp(start + min, hi);
            (start, (end - start) as u32)
        };
        let (x, w) = axis(x, w, self.left, self.right);
        let (y, h) = axis(y, h, self.top, self.bottom);
        (x, y, w, h)
    }
    /// Clamp the moving edge, never push the opposite anchor when handles cross.
    pub fn resize(&mut self, auto: WorldRect, axis: usize, far: bool, value: Option<i64>) {
        let (x, y, w, h) = self.apply(auto);
        let (lo, n, start, len) = if axis == 0 {
            (auto.0, auto.2, x, w)
        } else {
            (auto.1, auto.3, y, h)
        };
        let min = i64::from(n.min(MIN_TRIM_SIDE_PX));
        let edge = match (axis, far) {
            (0, false) => &mut self.left,
            (0, true) => &mut self.right,
            (_, false) => &mut self.top,
            (_, true) => &mut self.bottom,
        };
        *edge = value.map(|v| {
            if far {
                v.clamp(start + min, lo + i64::from(n))
            } else {
                v.clamp(lo, start + i64::from(len) - min)
            }
        });
    }
    pub fn translate(self, auto: WorldRect, delta: [i64; 2]) -> Self {
        let (x, y, w, h) = self.apply(auto);
        let mut out = self;
        for (axis, (origin, size, start, len)) in [(auto.0, auto.2, x, w), (auto.1, auto.3, y, h)]
            .into_iter()
            .enumerate()
        {
            let at = start
                .saturating_add(delta[axis])
                .clamp(origin, origin + i64::from(size - len));
            if at == start {
                continue;
            }
            let end = at + i64::from(len);
            let pair = (
                (at != origin).then_some(at),
                (end != origin + i64::from(size)).then_some(end),
            );
            if axis == 0 {
                (out.left, out.right) = pair;
            } else {
                (out.top, out.bottom) = pair;
            }
        }
        out
    }
}
impl PanoramicMinimap {
    pub fn auto_world(&self, mode: PanoramicCropMode) -> WorldRect {
        let (x, y, w, h) = self.output_rect(mode);
        (
            self.image.x + i64::from(x),
            self.image.y + i64::from(y),
            w,
            h,
        )
    }
    pub fn effective_output_rect(&self, mode: PanoramicCropMode, trim: ManualTrim) -> WorldRect {
        trim.apply(self.auto_world(mode))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anchors_follow_only_free_edges_and_clamp_to_small_images() {
        let mut t = ManualTrim::default();
        let r = (-120, -90, 200, 160);
        for (axis, far, v, expected) in [
            (0, false, -90, (-90, -90, 170, 160)),
            (1, false, -65, (-90, -65, 170, 135)),
            (0, true, 60, (-90, -65, 150, 135)),
            (1, true, 40, (-90, -65, 150, 105)),
            (0, false, 90, (28, -65, 32, 105)),
            (1, true, -70, (28, -65, 32, 32)),
        ] {
            t.resize(r, axis, far, Some(v));
            assert_eq!(t.apply(r), expected, "axis={axis} far={far}");
        }
        assert_eq!(t.translate(r, [-200, 200]).apply(r), (-120, 38, 32, 32));
        t.resize(r, 0, false, None);
        assert_eq!(t.apply((-200, -90, 320, 240)), (-200, -65, 260, 32));
        assert_eq!(t.apply((0, 0, 16, 8)), (0, 0, 16, 8));
    }
}
