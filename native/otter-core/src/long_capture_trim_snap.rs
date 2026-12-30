//! Build once per preview. At most 60 pixel lines + 2 crop and 2 viewport
//! edges per axis. Pointer queries scan the fixed shortlist without allocation.
use super::{trim::WorldRect, PanoramicMinimap};
#[derive(Default)]
pub struct SnapIndex {
    axes: [Vec<(u8, i64)>; 2],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snap {
    pub at: i64,
    pub release: bool,
}
impl SnapIndex {
    pub fn build(mm: &PanoramicMinimap) -> Self {
        let mut out = Self::default();
        let (pixels, size, offset, scaled) = if let Some(d) = &mm.detail {
            (&d.pixels, d.window.size, d.window.offset, d.window.scaled)
        } else {
            let size = [mm.image.width, mm.image.height];
            (&mm.image.pixels, size, [0; 2], size)
        };
        for (axis, (origin, n)) in [
            (mm.image.x, mm.envelope_size.0),
            (mm.image.y, mm.envelope_size.1),
        ]
        .into_iter()
        .enumerate()
        {
            out.axes[axis] = extract(pixels, size, axis, |p| {
                origin
                    + ((i64::from(p) + i64::from(offset[axis])) * i64::from(n)
                        + i64::from(scaled[axis]) / 2)
                        / i64::from(scaled[axis].max(1))
            });
        }
        out
    }
    pub fn nearest(
        &self,
        axis: usize,
        at: i64,
        radius: f64,
        auto: WorldRect,
        view: WorldRect,
        enabled: bool,
    ) -> Option<Snap> {
        if !enabled {
            return None;
        }
        let edges = |r: WorldRect| {
            if axis == 0 {
                [r.0, r.0 + i64::from(r.2)]
            } else {
                [r.1, r.1 + i64::from(r.3)]
            }
        };
        let [lo, hi] = edges(auto);
        [lo, hi]
            .into_iter()
            .map(|v| (4, v))
            .chain(self.axes[axis].iter().copied())
            .chain(edges(view).into_iter().map(|v| (1, v)))
            .filter(|&(_, v)| v >= lo && v <= hi && (v.abs_diff(at) as f64) <= radius)
            .min_by_key(|&(rank, v)| (std::cmp::Reverse(rank), v.abs_diff(at)))
            .map(|(rank, at)| Snap {
                at,
                release: rank == 4,
            })
    }
}
// Bounded probes per scanline even for a 1:1 detail image. Require a coherent
// signed step, not merely high texture. A flat gradient is not a whitespace gap.
fn extract(px: &[u8], size: [u32; 2], axis: usize, world: impl Fn(u32) -> i64) -> Vec<(u8, i64)> {
    let n = size[axis];
    let cross = size[1 - axis];
    if n < 4 || cross < 4 || u64::from(size[0]) * u64::from(size[1]) != (px.len() / 4) as u64 {
        return vec![];
    }
    let count = cross.min(80);
    let mut last = [0i32; 80];
    let mut lines = Vec::new();
    let mut blank = None;
    let mut prev_text = false;
    for i in 0..n {
        let (mut sum, mut square, mut up, mut down, mut variation) = (0, 0, 0, 0, 0);
        let mut valid = 0;
        for j in 0..count {
            let k = j * (cross - 1) / (count - 1);
            let (x, y) = if axis == 0 { (i, k) } else { (k, i) };
            let p = &px[((y * size[0] + x) as usize) * 4..];
            let l = (i32::from(p[0]) + 2 * i32::from(p[1]) + i32::from(p[2])) / 4;
            let old = std::mem::replace(&mut last[j as usize], if p[3] > 127 { l } else { -1 });
            if p[3] <= 127 {
                continue;
            }
            valid += 1;
            sum += l;
            square += l * l;
            if i != 0 && old >= 0 {
                let d = l - old;
                up += i32::from(d >= 24);
                down += i32::from(d <= -24);
                variation += d.abs();
            }
        }
        if valid * 4 < (count as i32) * 3 {
            blank = None;
            prev_text = false;
            continue;
        }
        let strength = up.max(down);
        if strength * 5 >= valid * 3 {
            lines.push((3, strength, i));
        }
        let variance = square * valid - sum * sum;
        let flat = variance <= 9 * valid * valid && variation <= valid * 4;
        if flat {
            if blank.is_none() && prev_text {
                blank = Some(i);
            }
        } else {
            if let Some(first) = blank.take() {
                if i - first >= 2 && (variance > 100 * valid * valid || variation > 12 * valid) {
                    for p in [first, (first + i) / 2, i] {
                        lines.push((2, (i - first).min(32) as i32, p));
                    }
                }
            }
            prev_text = variance > 100 * valid * valid || variation > 12 * valid;
        }
    }
    lines.sort_unstable_by_key(|&(r, s, i)| (std::cmp::Reverse((r, s)), i));
    lines
        .into_iter()
        .take(60)
        .map(|(r, _, i)| (r, world(i)))
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn structures_gaps_bounds_and_plain_gradients() {
        let mut px = vec![255u8; 100 * 100 * 4];
        for axis in 0..2 {
            let mut index = SnapIndex::default();
            for (i, p) in px.chunks_exact_mut(4).enumerate() {
                let (a, b) = if axis == 0 {
                    (i % 100, i / 100)
                } else {
                    (i / 100, i % 100)
                };
                p[..3].fill(if a < 18 {
                    30
                } else if (44..70).contains(&a) && !(50..60).contains(&a) && b % 3 == 0 {
                    80
                } else {
                    230
                });
            }
            index.axes[axis] = extract(&px, [100, 100], axis, i64::from);
            let snap = |at, on| index.nearest(axis, at, 8., (0, 0, 100, 100), (10, 10, 70, 70), on);
            for (at, target) in [(6, 0), (15, 18), (56, 55), (78, 80), (96, 100)] {
                assert_eq!(
                    snap(at, true),
                    Some(Snap {
                        at: target,
                        release: target == 0 || target == 100
                    }),
                    "{axis}:{at}"
                );
                assert_eq!(snap(at, false), None);
            }
            for (i, p) in px.chunks_exact_mut(4).enumerate() {
                p[..3].fill((i % 100 + i / 100) as u8);
            }
            assert!(extract(&px, [100, 100], axis, i64::from).is_empty());
            for (i, p) in px.chunks_exact_mut(4).enumerate() {
                p[..3].fill(if i % 2 == 0 { 0 } else { 255 });
            }
            assert_eq!(extract(&px, [100, 100], 0, i64::from).len(), 60);
        }
    }
}
