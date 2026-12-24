//! Restore local detail on textured backgrounds. A guide from the field/edge
//! fit controls colour and structure; donor tiles are strictly outside the mask.
use super::{edges::LIMIT as MAX_SIDE, pixels, InpaintError, PixelRect};

const R: usize = 3;
const STEP: usize = 4;
const MARGIN: usize = 22;
pub(super) const DENSE_SIDE: usize = 96;
const MAX_COST: usize = 27 * 30 + 100;
const SEARCH_BATCH: usize = 24;

// The last five signature bytes are zero, so two full 16-byte comparisons
// have exactly the same cost as the original nine RGB samples.
struct Tile {
    x: u32,
    y: u32,
    samples: [u8; 32],
    total: u16,
    uses: u16,
}

fn capacity(area: PixelRect, spacing: usize) -> usize {
    (area.width - 2 * R).div_ceil(spacing) * (area.height - 2 * R).div_ceil(spacing)
}

pub(super) fn eligible(src: &[u8], rect: PixelRect, target: PixelRect) -> bool {
    if !(16..=MAX_SIDE).contains(&target.width)
        || !(16..=MAX_SIDE).contains(&target.height)
        || target.x - rect.x < R
        || target.y - rect.y < R
        || rect.right() - target.right() < R
        || rect.bottom() - target.bottom() < R
        || src.chunks_exact(4).any(|p| p[3] != 255)
    {
        return false;
    }
    let stride = rect.width;
    let r = PixelRect {
        x: target.x - rect.x,
        y: target.y - rect.y,
        ..target
    };
    // A ruled edge or parallel ripples alone do not justify copying detail.
    let (mut changes, mut sharp, mut total) = ([0usize; 2], 0, 0);
    let mut smooth_faces = 0;
    for (x, y, len, step, offsets) in [
        (r.x, r.y - 1, r.width, 4, [-4, -(stride as isize) * 4]),
        (r.x, r.bottom(), r.width, 4, [-4, stride as isize * 4]),
        (
            r.x - 1,
            r.y,
            r.height,
            stride * 4,
            [-4, -(stride as isize) * 4],
        ),
        (
            r.right(),
            r.y,
            r.height,
            stride * 4,
            [4, -(stride as isize) * 4],
        ),
    ] {
        let start = (y * stride + x) * 4;
        let (mut run, mut smooth) = (0, false);
        for k in 1..len {
            let i = start + k * step;
            for (count, offset) in changes.iter_mut().zip(offsets) {
                let j = i.checked_add_signed(offset).expect("two known border rows");
                let delta = (0..3)
                    .map(|c| usize::from(src[i + c].abs_diff(src[j + c])))
                    .sum::<usize>();
                *count += usize::from((11..=144).contains(&delta));
                sharp += usize::from(delta > 180);
                if offset == -(step as isize) {
                    run = if delta < 11 { run + 1 } else { 0 };
                    smooth |= run * 2 >= len;
                }
            }
            total += 1;
        }
        smooth_faces += usize::from(smooth);
    }
    // Do not stretch a sharp silhouette over a quiet background, or carry
    // texture across a large selection with two mostly featureless sides.
    if target.width.max(target.height) > DENSE_SIDE
        && (smooth_faces >= 2 || (smooth_faces == 1 && sharp > 0))
    {
        return false;
    }
    changes[0].min(changes[1]) * 6 > total
        && (changes[0] + changes[1]) * 3 > total * 2
        && sharp * 8 < total
}

// Sparse, overlapping tiles keep the search bounded even on a large canvas.
fn donors(
    src: &[u8],
    size: (usize, usize),
    target: PixelRect,
    area: PixelRect,
    spacing: usize,
) -> Vec<Tile> {
    let mut tiles = Vec::with_capacity(capacity(area, spacing));
    for y in (area.y + R..area.bottom() - R).step_by(spacing) {
        for x in (area.x + R..area.right() - R).step_by(spacing) {
            if x + R >= target.x
                && x < target.right() + R
                && y + R >= target.y
                && y < target.bottom() + R
            {
                continue;
            }
            let valid = (y - R..=y + R).all(|row| {
                let start = (row * size.0 + x - R) * 4;
                (start..start + (2 * R + 1) * 4).step_by(4).all(|i| {
                    src[i + 3] == 255
                        && (0..3).all(|c| {
                            (i == start || src[i + c].abs_diff(src[i + c - 4]) <= 90)
                                && (row == y - R
                                    || src[i + c].abs_diff(src[i + c - size.0 * 4]) <= 90)
                        })
                })
            });
            if valid {
                let samples = samples(src, (y * size.0 + x) * 4, size.0);
                tiles.push(Tile {
                    x: x as u32,
                    y: y as u32,
                    total: total(&samples),
                    samples,
                    uses: 0,
                });
            }
        }
    }
    tiles.sort_unstable_by_key(|t| t.total);
    tiles
}

fn signature(index: usize, width: usize) -> [usize; 9] {
    std::array::from_fn(|k| index + ((k / 3) * width + k % 3) * 8 - (width + 1) * 8)
}

fn samples(src: &[u8], mid: usize, width: usize) -> [u8; 32] {
    let mut result = [0; 32];
    for (dst, p) in result.chunks_exact_mut(3).zip(signature(mid, width)) {
        dst.copy_from_slice(&src[p..p + 3]);
    }
    result
}

fn total(samples: &[u8; 32]) -> u16 {
    samples.iter().map(|&v| u16::from(v)).sum()
}

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
#[inline]
fn difference(a: &[u8; 32], b: &[u8; 32]) -> usize {
    use std::arch::x86_64::*;
    // SAFETY: SSE2 is enabled at compile time; both unaligned reads are
    // fully within each 32-byte array. The four partial sums fit in u16.
    unsafe {
        let score = |i| {
            _mm_sad_epu8(
                _mm_loadu_si128(a.as_ptr().add(i).cast()),
                _mm_loadu_si128(b.as_ptr().add(i).cast()),
            )
        };
        let pair = _mm_add_epi64(score(0), score(16));
        _mm_cvtsi128_si32(_mm_add_epi64(pair, _mm_srli_si128::<8>(pair))) as usize
    }
}

#[cfg(not(all(target_arch = "x86_64", target_feature = "sse2")))]
fn difference(a: &[u8; 32], b: &[u8; 32]) -> usize {
    (0..32).map(|i| usize::from(a[i].abs_diff(b[i]))).sum()
}

fn best_tile(
    width: usize,
    tiles: &mut [Tile],
    guide: &[u8],
    pitch: usize,
    mid: usize,
    neighbors: [usize; 2],
) -> Option<usize> {
    let sample = samples(guide, mid, pitch);
    let target = total(&sample);
    // Compute the expected source positions once per search, including
    // the original row wrap when the left neighbour was near the right edge.
    let expected = std::array::from_fn::<_, 2, _>(|k| {
        let pos = neighbors[k] / 4 + STEP * [1, width][k];
        (pos % width, pos / width)
    });
    // Visit contiguous batches outwards from the nearest sum. The difference
    // of sums bounds the RGB cost from below; equality still needs a raster tie-break.
    let split = tiles.partition_point(|t| t.total < target);
    let (mut lo, mut hi) = (split, split);
    let mut best = (MAX_COST, usize::MAX, None);
    while lo > 0 || hi < tiles.len() {
        let left = if lo > 0 {
            target - tiles[lo - 1].total
        } else {
            u16::MAX
        };
        let right = if hi < tiles.len() {
            tiles[hi].total - target
        } else {
            u16::MAX
        };
        if usize::from(left.min(right)) > best.0 {
            break;
        }
        let range = if left <= right {
            let end = lo;
            lo = lo.saturating_sub(SEARCH_BATCH);
            lo..end
        } else {
            let start = hi;
            hi = (hi + SEARCH_BATCH).min(tiles.len());
            start..hi
        };
        for index in range {
            let tile = &tiles[index];
            let diff = difference(&tile.samples, &sample);
            if diff > best.0 {
                continue;
            }
            let (x, y) = (tile.x as usize, tile.y as usize);
            let i = (y * width + x) * 4;
            // Discourage repeated stamps without excluding unique close matches.
            let mut cost = usize::from(tile.uses.min(8)) * 16;
            for (previous, (ex, ey)) in neighbors.into_iter().zip(expected) {
                if previous == 0 {
                    continue;
                }
                let delta = x.abs_diff(ex) + y.abs_diff(ey);
                cost += delta.min(10) * 5;
                if previous == i {
                    cost += 160;
                }
            }
            cost += diff;
            if (cost, i) < (best.0, best.1) {
                best = (cost, i, Some(index));
            }
        }
    }
    tiles[best.2?].uses += 1;
    Some(best.1)
}

// Coarse-to-fine relaxation anchors the colour guide to the immediate known
// perimeter instead of dragging a distant shadow across the entire patch.
// The future accumulation buffer holds one simultaneous update and the initial
// fit. No extra image-sized allocation or directional scan bias.
fn relax_guide(
    out: &mut [u8],
    pitch: usize,
    origin: usize,
    target: PixelRect,
    projected: bool,
    scratch: &mut [[u32; 4]],
    cancelled: &dyn Fn() -> bool,
) -> Result<(), InpaintError> {
    let (w, h) = (target.width, target.height);
    let keep_fit = !projected && w.max(h) <= DENSE_SIDE;
    let steps: &[usize] = if projected {
        &[2, 1]
    } else if keep_fit {
        &[16, 8, 4, 2, 1]
    } else {
        // On wider gaps the initial field can carry long streaks. Reach
        // farther from the perimeter instead of mixing that fit back in.
        &[32, 16, 8, 4, 2, 1]
    };
    for &step in steps {
        if cancelled() {
            return Err(InpaintError::Cancelled);
        }
        for y in 0..h {
            let (up, down) = ((y + 1).min(step), (h - y).min(step));
            for x in 0..w {
                let (left, right) = ((x + 1).min(step), (w - x).min(step));
                let i = (origin + y * pitch + x) * 4;
                let state = &mut scratch[y * w + x];
                if keep_fit && step == steps[0] {
                    state[3] = u32::from_le_bytes(out[i..i + 4].try_into().unwrap());
                }
                // Non-uniform four-neighbour Laplace stencil: clamp each
                // arm at the first known pixel and give shorter arms more weight.
                let a = up * down * (up + down);
                let b = left * right * (left + right);
                let scale = a * (left + right) + b * (up + down);
                for c in 0..3 {
                    let k = i + c;
                    let l = out[k - left * 4] as usize;
                    let r = out[k + right * 4] as usize;
                    let u = out[k - up * pitch * 4] as usize;
                    let d = out[k + down * pitch * 4] as usize;
                    let mean = if left == step && right == step && up == step && down == step {
                        (l + r + u + d + 2) / 4
                    } else {
                        (a * (right * l + left * r) + b * (down * u + up * d) + scale / 2) / scale
                    };
                    let value = if projected {
                        (mean + out[k] as usize).div_ceil(2)
                    } else if keep_fit && step == 1 {
                        // Keep some broad shading, but cap inherited streaks at 8 levels.
                        let initial = state[3].to_le_bytes()[c] as usize;
                        (3 * mean + initial.clamp(mean.saturating_sub(32), mean + 32) + 2) / 4
                    } else {
                        mean
                    };
                    state[c] = value as u32;
                }
            }
        }
        for (y, row) in scratch.chunks_exact(w).enumerate() {
            let start = (origin + y * pitch) * 4;
            for (p, s) in out[start..].chunks_exact_mut(4).zip(row) {
                p[..3].copy_from_slice(&[s[0] as u8, s[1] as u8, s[2] as u8]);
            }
        }
    }
    scratch.fill([0; 4]);
    Ok(())
}

pub(super) fn restore(
    src: &[u8],
    size: (usize, usize),
    out: &mut [u8],
    rect: PixelRect,
    target: PixelRect,
    projected: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), InpaintError> {
    let area = target.padded(MARGIN, size);
    // Thin the exterior grid, not the overlapping output tiles. Use the same
    // stride for the lease and for sampling even when the margin is clipped.
    let spacing = if target.width.max(target.height) > DENSE_SIDE {
        5
    } else {
        3
    };
    let _lease = pixels::reserve(
        capacity(area, spacing) * size_of::<Tile>()
            + target.width * target.height * size_of::<[u32; 4]>(),
    )
    .ok_or(InpaintError::Budget)?;
    if cancelled() {
        return Err(InpaintError::Cancelled);
    }
    let mut tiles = donors(src, size, target, area, spacing);
    if tiles.is_empty() {
        return Ok(());
    }
    let mut sums = vec![[0u32; 4]; target.width * target.height];
    let origin = (target.y - rect.y) * rect.width + target.x - rect.x;
    relax_guide(
        out, rect.width, origin, target, projected, &mut sums, cancelled,
    )?;
    if !projected {
        if cancelled() {
            return Err(InpaintError::Cancelled);
        }
        let corner = (origin - rect.width - 1) * 4;
        super::edges::refine_texture(
            &mut out[corner..],
            rect.width * 4,
            target.width,
            target.height,
        );
    }
    let mut above = [0; MAX_SIDE];
    for y in (0..target.height).step_by(STEP) {
        let mut left = 0;
        if cancelled() {
            return Err(InpaintError::Cancelled);
        }
        for x in (0..target.width).step_by(STEP) {
            let mid = (origin + y * rect.width + x) * 4;
            let Some(from) = best_tile(size.0, &mut tiles, out, rect.width, mid, [left, above[x]])
            else {
                left = 0;
                above[x] = 0;
                continue;
            };
            left = from;
            above[x] = from;
            // Transfer fine variation, not the donor's overall tint. Correct
            // three fifths of its mean offset to keep some coarse detail too.
            let mut bias = [0i32; 3];
            let mut mean = [0i32; 3];
            for (p, q) in signature(from, size.0)
                .into_iter()
                .zip(signature(mid, rect.width))
            {
                for c in 0..3 {
                    mean[c] += i32::from(src[p + c]);
                    bias[c] += i32::from(out[q + c]) - i32::from(src[p + c]);
                }
            }
            for ty in y.saturating_sub(R)..=(y + R).min(target.height - 1) {
                for tx in x.saturating_sub(R)..=(x + R).min(target.width - 1) {
                    let index =
                        from - (size.0 + 1) * R * 4 + ((ty + R - y) * size.0 + (tx + R - x)) * 4;
                    let weight =
                        (((STEP - x.abs_diff(tx)) * (STEP - y.abs_diff(ty))) as u32).pow(2);
                    let sum = &mut sums[ty * target.width + tx];
                    for c in 0..3 {
                        let v = i32::from(src[index + c]);
                        // Restore contrast lost to overlapping tiles, without
                        // amplifying a strong edge or transferring a colour cast.
                        let detail =
                            ((v - mean[c] / 9) / if projected { 3 } else { 2 }).clamp(-9, 9);
                        sum[c] += weight * (v + detail + bias[c] / 15).clamp(0, 255) as u32;
                    }
                    sum[3] += weight;
                }
            }
        }
    }
    for (k, sum) in sums.into_iter().enumerate() {
        if sum[3] == 0 {
            continue;
        }
        let (x, y) = (k % target.width, k / target.width);
        let i = (origin + y * rect.width + x) * 4;
        let rim = x == 0 || y == 0 || x + 1 == target.width || y + 1 == target.height;
        for c in 0..3 {
            let tile = (sum[c] + sum[3] / 2) / sum[3];
            let guide = u32::from(out[i + c]);
            // Limit colour drift when a matching tile only covers part of an edge.
            let weight = 85u32.saturating_sub(guide.abs_diff(tile)).clamp(10, 65);
            let weight = if rim { weight / 2 } else { weight };
            out[i + c] = ((tile * weight + guide * (80 - weight) + 40) / 80) as u8;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "magic_inpaint_texture_tests.rs"]
mod tests;
