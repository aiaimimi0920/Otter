//! Deterministic OKLab seeding and nearest-center assignment; keep accumulation in sample order.
use super::{Cluster, Lab, CLUSTERS};

pub(super) fn distance(a: Lab, b: Lab) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

pub(super) fn nearest(value: Lab, centers: &[Lab]) -> (usize, f32) {
    let mut best = (0, f32::INFINITY);
    for (i, &c) in centers.iter().enumerate() {
        let d = distance(value, c);
        if d < best.1 {
            best = (i, d);
        }
    }
    best
}

fn seed_centers(samples: &[Lab], seed: Lab) -> Vec<Lab> {
    let mut centers = vec![seed];
    let mut distances = vec![f32::INFINITY; samples.len()];
    while centers.len() < CLUSTERS {
        let latest = centers[centers.len() - 1];
        let mut farthest = (seed, 0.);
        for (&point, best) in samples.iter().zip(&mut distances) {
            let d = distance(point, latest);
            // Distances are finite and nonnegative; only the initial bound can be infinite.
            *best = if d < *best { d } else { *best };
            // Seeding breaks ties toward the last sample, unlike nearest assignment.
            if *best >= farthest.1 {
                farthest = (point, *best);
            }
        }
        if farthest.1 == 0. {
            break;
        }
        centers.push(farthest.0);
    }
    centers
}

pub(super) fn fit(samples: &[Lab], seed: Lab) -> [Cluster; CLUSTERS] {
    let mut centers = seed_centers(samples, seed);
    let mut weights = [Cluster::default(); CLUSTERS];
    for _ in 0..12 {
        weights.fill(Cluster::default());
        let assignment = Assignment::new(&centers);
        for &p in samples {
            let c = &mut weights[assignment.closest(p).0];
            c.count += 1;
            for (sum, v) in c.lab.iter_mut().zip(p) {
                *sum += v;
            }
        }
        for (i, c) in weights.iter_mut().take(centers.len()).enumerate() {
            if c.count != 0 {
                c.lab = c.lab.map(|sum| sum / c.count as f32);
                centers[i] = c.lab;
            }
        }
    }
    weights
}

#[cfg(not(all(target_arch = "x86_64", target_feature = "sse")))]
pub(super) struct Assignment<'a>(&'a [Lab]);

#[cfg(not(all(target_arch = "x86_64", target_feature = "sse")))]
impl<'a> Assignment<'a> {
    pub(super) fn new(centers: &'a [Lab]) -> Self {
        Self(centers)
    }

    pub(super) fn closest(&self, p: Lab) -> (usize, f32) {
        nearest(p, self.0)
    }
}

#[cfg(all(target_arch = "x86_64", target_feature = "sse"))]
pub(super) use x64::Assignment;

#[cfg(all(target_arch = "x86_64", target_feature = "sse"))]
mod x64 {
    use super::{Lab, CLUSTERS};
    use std::arch::x86_64::*;

    pub(in super::super) struct Assignment([__m128; 3], [__m128; 3]);

    impl Assignment {
        pub(in super::super) fn new(centers: &[Lab]) -> Self {
            let mut lanes = [[f32::INFINITY; CLUSTERS]; 3];
            for (i, &[l, a, b]) in centers.iter().enumerate() {
                lanes[0][i] = l;
                lanes[1][i] = a;
                lanes[2][i] = b;
            }
            // SAFETY: this module is compiled only with SSE enabled, with no pointer loads.
            unsafe {
                Self(
                    lanes.map(|[a, b, c, d, _, _, _, _]| _mm_setr_ps(a, b, c, d)),
                    lanes.map(|[_, _, _, _, a, b, c, d]| _mm_setr_ps(a, b, c, d)),
                )
            }
        }

        #[inline]
        pub(in super::super) fn closest(&self, [l, a, b]: Lab) -> (usize, f32) {
            // SAFETY: compile-time SSE guard; all operands are register values.
            unsafe {
                let [l, a, b] = [l, a, b].map(|v| _mm_set1_ps(v));
                let distances = |[ls, as_, bs]: [__m128; 3]| {
                    let dl = _mm_sub_ps(l, ls);
                    let da = _mm_sub_ps(a, as_);
                    let db = _mm_sub_ps(b, bs);
                    _mm_add_ps(
                        _mm_add_ps(_mm_mul_ps(dl, dl), _mm_mul_ps(da, da)),
                        _mm_mul_ps(db, db),
                    )
                };
                let left = distances(self.0);
                let right = distances(self.1);
                let paired = _mm_min_ps(left, right);
                let halves = _mm_min_ps(paired, _mm_shuffle_ps::<0x4e>(paired, paired));
                let min = _mm_min_ps(halves, _mm_shuffle_ps::<0xb1>(halves, halves));
                // Unused lanes are at infinite distance. First set bit preserves scalar ties.
                let matches = _mm_movemask_ps(_mm_cmpeq_ps(left, min))
                    | (_mm_movemask_ps(_mm_cmpeq_ps(right, min)) << 4);
                (matches.trailing_zeros() as usize, _mm_cvtss_f32(min))
            }
        }
    }
}
