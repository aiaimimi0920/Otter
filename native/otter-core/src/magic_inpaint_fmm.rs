//! Bounded Telea Fast Marching Method (FMM) directional-gradient inpainting kernel.
//! Operates on straight/premultiplied PBGRA tiles capped at `FMM_TILE_LIMIT x FMM_TILE_LIMIT`.
use crate::{
    pixels,
    translation_color_fit::{self as color, Rgb},
};
use std::{cmp::Ordering, collections::BinaryHeap};

pub const FMM_TILE_LIMIT: usize = 512;
// Horizontal half-width of each scanline in the radius-four disk, indexed
// by |dy|. Preserve the original accumulation order, including at tile edges.
const DISK: [usize; 5] = [4, 3, 3, 2, 0];
const KNOWN: u8 = 0;
const BAND: u8 = 1;
const INSIDE: u8 = 2;
const LARGE_T: f32 = 1.0e9;

#[test]
fn full_tile_fits_compact_scratch_and_repairs_the_last_pixel() {
    let n = FMM_TILE_LIMIT;
    assert!(scratch_bytes(n, n).unwrap() <= 25 * n * n);
    let mut mask = vec![0; n * n];
    let mut pixels = [40u8, 80, 160, 255].repeat(n * n);
    mask[n * n - 1] = 1;
    let last = pixels.len() - 4;
    pixels[last..].copy_from_slice(&[0, 0, 0, 128]);
    run_tile(&mut pixels, n, n, &mask, &|| false).unwrap();
    assert_eq!(&pixels[last..], &[20, 40, 80, 128]);
    assert!(pixels[..last]
        .chunks_exact(4)
        .all(|p| p == [40, 80, 160, 255]));
}

#[derive(Clone, Copy)]
struct HeapItem {
    dist: f32,
    // The largest accepted tile contains only 512 * 512 pixels.
    idx: u32,
}

impl PartialEq for HeapItem {
    fn eq(&self, other: &Self) -> bool {
        self.dist.to_bits() == other.dist.to_bits() && self.idx == other.idx
    }
}
impl Eq for HeapItem {}
impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap ordered by arrival distance `dist`.
        other
            .dist
            .total_cmp(&self.dist)
            .then_with(|| other.idx.cmp(&self.idx))
    }
}

/// Scratch memory upper bound in bytes for a `w * h` tile.
pub(crate) fn scratch_bytes(w: usize, h: usize) -> Option<usize> {
    let area = w.checked_mul(h)?;
    // Float RGB, flags, distance and a bounded narrow-band heap. Alpha stays
    // in the original patch until the final in-place write.
    area.checked_mul(12 + 1 + 4 + std::mem::size_of::<HeapItem>())
}

/// Inpaint pixels where `mask[i] != 0` inside a `w x h` PBGRA buffer (`rgba` in-place).
/// Strictly caps tile size to `FMM_TILE_LIMIT x FMM_TILE_LIMIT` and leases scratch via `pixels::reserve`.
pub(crate) fn run_tile(
    patch_bgra: &mut [u8],
    w: usize,
    h: usize,
    mask: &[u8],
    cancelled: &dyn Fn() -> bool,
) -> Result<(), bool> {
    if w == 0 || h == 0 || w > FMM_TILE_LIMIT || h > FMM_TILE_LIMIT {
        return Err(false);
    }
    let area = w * h;
    if mask.len() != area || patch_bgra.len() != area * 4 {
        return Err(false);
    }
    let scratch = scratch_bytes(w, h).ok_or(false)?;
    let _lease = pixels::reserve(scratch).ok_or(false)?;

    let mut rgb = vec![[0f32; 3]; area];
    let mut flags = vec![KNOWN; area];
    let mut dist = vec![0.0f32; area];

    for i in 0..area {
        let px = &patch_bgra[i * 4..i * 4 + 4];
        let s = color::straight(px);
        rgb[i] = [f32::from(s[0]), f32::from(s[1]), f32::from(s[2])];
        if mask[i] != 0 {
            flags[i] = INSIDE;
            dist[i] = LARGE_T;
        }
    }

    let mut heap = BinaryHeap::with_capacity(area);
    // Seed narrow band with unknown pixels 4-adjacent to known pixels.
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if flags[idx] != INSIDE {
                continue;
            }
            let touches_known = (x > 0 && flags[idx - 1] == KNOWN)
                || (x + 1 < w && flags[idx + 1] == KNOWN)
                || (y > 0 && flags[idx - w] == KNOWN)
                || (y + 1 < h && flags[idx + w] == KNOWN);
            if touches_known {
                flags[idx] = BAND;
                dist[idx] = solve_eikonal(x, y, w, h, &flags, &dist);
                heap.push(HeapItem {
                    dist: dist[idx],
                    idx: idx as u32,
                });
            }
        }
    }

    let mut steps = 0usize;
    while let Some(item) = heap.pop() {
        let idx = item.idx as usize;
        if flags[idx] == KNOWN {
            continue;
        }
        steps += 1;
        if steps & 1023 == 0 && cancelled() {
            return Err(true);
        }
        let x = idx % w;
        let y = idx / w;
        rgb[idx] = telea_sample(x, y, w, h, &flags, &dist, &rgb);
        flags[idx] = KNOWN;

        let neighbors = [
            (x > 0).then(|| (x - 1, y)),
            (x + 1 < w).then(|| (x + 1, y)),
            (y > 0).then(|| (x, y - 1)),
            (y + 1 < h).then(|| (x, y + 1)),
        ];
        for (nx, ny) in neighbors.into_iter().flatten() {
            let nidx = ny * w + nx;
            if flags[nidx] == KNOWN {
                continue;
            }
            let t = solve_eikonal(nx, ny, w, h, &flags, &dist);
            if flags[nidx] == INSIDE || t < dist[nidx] {
                dist[nidx] = t;
                flags[nidx] = BAND;
                if heap.len() == area {
                    // Discard superseded entries before charging more scratch.
                    heap.retain(|entry| {
                        let i = entry.idx as usize;
                        flags[i] == BAND && entry.dist == dist[i]
                    });
                }
                heap.push(HeapItem {
                    dist: t,
                    idx: nidx as u32,
                });
            }
        }
    }

    // Write back premultiplied BGRA strictly for masked pixels.
    for i in 0..area {
        if mask[i] == 0 {
            continue;
        }
        let a = patch_bgra[i * 4 + 3];
        let s: Rgb = [
            rgb[i][0].round().clamp(0.0, 255.0) as u8,
            rgb[i][1].round().clamp(0.0, 255.0) as u8,
            rgb[i][2].round().clamp(0.0, 255.0) as u8,
        ];
        let [r, g, b] = if a == 255 {
            s
        } else {
            s.map(|v| ((u16::from(v) * u16::from(a) + 127) / 255) as u8)
        };
        patch_bgra[i * 4..i * 4 + 4].copy_from_slice(&[b, g, r, a]);
    }
    Ok(())
}

/// Solve upwind Eikonal equation `|grad T| = 1` using known horizontal/vertical neighbors.
#[inline]
fn solve_eikonal(x: usize, y: usize, w: usize, h: usize, flags: &[u8], dist: &[f32]) -> f32 {
    let idx = y * w + x;
    let tx = min_known(
        (x > 0).then(|| idx - 1),
        (x + 1 < w).then(|| idx + 1),
        flags,
        dist,
    );
    let ty = min_known(
        (y > 0).then(|| idx - w),
        (y + 1 < h).then(|| idx + w),
        flags,
        dist,
    );
    match (tx, ty) {
        (Some(a), Some(b)) => {
            let d = (a - b).abs();
            if d >= 1.0 {
                a.min(b) + 1.0
            } else {
                0.5 * (a + b + (2.0 - d * d).max(0.0).sqrt())
            }
        }
        (Some(a), None) | (None, Some(a)) => a + 1.0,
        (None, None) => LARGE_T,
    }
}

#[inline]
fn min_known(a: Option<usize>, b: Option<usize>, flags: &[u8], dist: &[f32]) -> Option<f32> {
    let va = a.filter(|&i| flags[i] == KNOWN).map(|i| dist[i]);
    let vb = b.filter(|&i| flags[i] == KNOWN).map(|i| dist[i]);
    match (va, vb) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

/// Estimate pixel `rgb[p]` via Telea directional, distance, and level-set weights + gradient continuation.
fn telea_sample(
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    flags: &[u8],
    dist: &[f32],
    rgb: &[[f32; 3]],
) -> [f32; 3] {
    let idx = y * w + x;
    let tp = dist[idx];
    let (gx_t, gy_t) = dist_gradient(x, y, w, h, flags, dist);

    let radius = DISK.len() - 1;
    let y0 = y.saturating_sub(radius);
    let y1 = (y + radius).min(h - 1);

    let mut sum = [0.0f32; 3];
    let mut w_sum = 0.0f32;
    let mut plain_sum = [0.0f32; 3];

    for qy in y0..=y1 {
        let reach = DISK[y.abs_diff(qy)];
        let x0 = x.saturating_sub(reach);
        let x1 = (x + reach).min(w - 1);
        let dy = y as f32 - qy as f32;
        for qx in x0..=x1 {
            let qidx = qy * w + qx;
            // The center is still BAND until this estimate returns.
            if flags[qidx] != KNOWN {
                continue;
            }
            let dx = x as f32 - qx as f32;
            let d2 = dx * dx + dy * dy;
            let d = d2.sqrt();
            let dir = ((gx_t * dx + gy_t * dy) / d).abs().max(1.0e-3);
            let dst = 1.0 / d2;
            let lev = 1.0 / (1.0 + (tp - dist[qidx]).abs());
            let weight = dir * dst * lev;

            let qrgb = rgb[qidx];
            plain_sum[0] += weight * qrgb[0];
            plain_sum[1] += weight * qrgb[1];
            plain_sum[2] += weight * qrgb[2];

            let (ix, iy) = image_gradient(qx, qy, w, h, flags, rgb);
            for c in 0..3 {
                // Clamp directional extrapolation to prevent ringing on high-contrast edges.
                let ext = (ix[c] * dx + iy[c] * dy).clamp(-24.0, 24.0);
                sum[c] += weight * (qrgb[c] + ext);
            }
            w_sum += weight;
        }
    }

    if w_sum <= 1.0e-6 {
        return rgb[idx];
    }
    // Blend 70% gradient-continued + 30% direct weighted mean for crisp stripes without overshoot.
    [
        ((sum[0] / w_sum) * 0.7 + (plain_sum[0] / w_sum) * 0.3).clamp(0.0, 255.0),
        ((sum[1] / w_sum) * 0.7 + (plain_sum[1] / w_sum) * 0.3).clamp(0.0, 255.0),
        ((sum[2] / w_sum) * 0.7 + (plain_sum[2] / w_sum) * 0.3).clamp(0.0, 255.0),
    ]
}

#[inline]
fn dist_gradient(x: usize, y: usize, w: usize, h: usize, flags: &[u8], dist: &[f32]) -> (f32, f32) {
    let idx = y * w + x;
    let gx = match (
        x > 0 && flags[idx - 1] == KNOWN,
        x + 1 < w && flags[idx + 1] == KNOWN,
    ) {
        (true, true) => 0.5 * (dist[idx + 1] - dist[idx - 1]),
        (true, false) => dist[idx] - dist[idx - 1],
        (false, true) => dist[idx + 1] - dist[idx],
        (false, false) => 0.0,
    };
    let gy = match (
        y > 0 && flags[idx - w] == KNOWN,
        y + 1 < h && flags[idx + w] == KNOWN,
    ) {
        (true, true) => 0.5 * (dist[idx + w] - dist[idx - w]),
        (true, false) => dist[idx] - dist[idx - w],
        (false, true) => dist[idx + w] - dist[idx],
        (false, false) => 0.0,
    };
    let norm = (gx * gx + gy * gy).sqrt();
    if norm > 1.0e-5 {
        (gx / norm, gy / norm)
    } else {
        (0.0, 0.0)
    }
}

#[inline]
fn image_gradient(
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    flags: &[u8],
    rgb: &[[f32; 3]],
) -> ([f32; 3], [f32; 3]) {
    let idx = y * w + x;
    let axis = |neg: Option<usize>, pos: Option<usize>| -> [f32; 3] {
        let neg = neg.filter(|&i| flags[i] == KNOWN);
        let pos = pos.filter(|&i| flags[i] == KNOWN);
        match (neg, pos) {
            (Some(a), Some(b)) => [
                0.5 * (rgb[b][0] - rgb[a][0]),
                0.5 * (rgb[b][1] - rgb[a][1]),
                0.5 * (rgb[b][2] - rgb[a][2]),
            ],
            (Some(a), None) => [
                rgb[idx][0] - rgb[a][0],
                rgb[idx][1] - rgb[a][1],
                rgb[idx][2] - rgb[a][2],
            ],
            (None, Some(b)) => [
                rgb[b][0] - rgb[idx][0],
                rgb[b][1] - rgb[idx][1],
                rgb[b][2] - rgb[idx][2],
            ],
            (None, None) => [0.0; 3],
        }
    };
    (
        axis((x > 0).then(|| idx - 1), (x + 1 < w).then(|| idx + 1)),
        axis((y > 0).then(|| idx - w), (y + 1 < h).then(|| idx + w)),
    )
}
