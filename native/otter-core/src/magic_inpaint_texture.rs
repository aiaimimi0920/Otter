//! Restore local detail on textured backgrounds. A guide from the field/edge
//! fit controls colour and structure; donor tiles are strictly outside the mask.
use super::{pixels, InpaintError, PixelRect};

const R: usize = 3;
const STEP: usize = 4;
const MARGIN: usize = 22;
const MAX_SIDE: usize = 96;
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

fn capacity(area: PixelRect) -> usize {
    ((area.width - 2 * R).div_ceil(3)) * ((area.height - 2 * R).div_ceil(3))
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
        for k in 1..len {
            let i = start + k * step;
            for (count, offset) in changes.iter_mut().zip(offsets) {
                let j = i.checked_add_signed(offset).expect("two known border rows");
                let delta = (0..3)
                    .map(|c| usize::from(src[i + c].abs_diff(src[j + c])))
                    .sum::<usize>();
                *count += usize::from((11..=144).contains(&delta));
                sharp += usize::from(delta > 180);
            }
            total += 1;
        }
    }
    changes[0].min(changes[1]) * 6 > total
        && (changes[0] + changes[1]) * 3 > total * 2
        && sharp * 8 < total
}

// Sparse, overlapping tiles keep the search bounded even on a large canvas.
fn donors(src: &[u8], size: (usize, usize), target: PixelRect, area: PixelRect) -> Vec<Tile> {
    let mut tiles = Vec::with_capacity(capacity(area));
    for y in (area.y + R..area.bottom() - R).step_by(3) {
        for x in (area.x + R..area.right() - R).step_by(3) {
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
    let steps: &[usize] = if projected {
        &[2, 1]
    } else {
        &[16, 8, 4, 2, 1]
    };
    let (w, h) = (target.width, target.height);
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
                if !projected && step == steps[0] {
                    state[3] = u32::from_le_bytes(out[i..i + 4].try_into().unwrap());
                }
                // Non-uniform four-neighbour Laplace stencil: clamp each
                // arm at the first known pixel and give shorter arms more weight.
                let a = up * down * (up + down);
                let b = left * right * (left + right);
                let scale = a * (left + right) + b * (up + down);
                for c in 0..3 {
                    let k = i + c;
                    let row =
                        right * out[k - left * 4] as usize + left * out[k + right * 4] as usize;
                    let col = down * out[k - up * pitch * 4] as usize
                        + up * out[k + down * pitch * 4] as usize;
                    let mean = (a * row + b * col + scale / 2) / scale;
                    let value = if projected {
                        (mean + out[k] as usize).div_ceil(2)
                    } else if step == 1 {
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
    let _lease = pixels::reserve(
        capacity(area) * size_of::<Tile>() + target.width * target.height * size_of::<[u32; 4]>(),
    )
    .ok_or(InpaintError::Budget)?;
    if cancelled() {
        return Err(InpaintError::Cancelled);
    }
    let mut tiles = donors(src, size, target, area);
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
mod tests {
    use super::super::{inpaint_region, InpaintEngine, MaskShape, PixelRect, Pixels};
    use super::{best_tile, total, Tile};

    #[test]
    fn search_matches_scalar_cost_and_keeps_ties_across_batches() {
        let guide = [128; 5 * 5 * 4];
        let target = super::samples(&guide, 12 * 4, 5);
        let mut tiles = Vec::new();
        for x in 0..96 {
            let mut samples = target;
            for (i, pair) in samples[..26].chunks_exact_mut(2).enumerate() {
                let delta = (16 + (x * 53 + i * 71) % 112) as u8;
                pair.copy_from_slice(&[128 - delta, 128 + delta]);
            }
            samples[26] = if x % 2 == 0 { 127 } else { 129 };
            if x == 4 || x == 80 {
                samples[..27].fill(if x == 4 { 129 } else { 127 });
            }
            let scalar: usize = samples[..27]
                .iter()
                .map(|v| usize::from(v.abs_diff(128)))
                .sum();
            assert_eq!(super::difference(&samples, &target), scalar, "x={x}");
            tiles.push(Tile {
                x: x as u32,
                y: 4,
                total: total(&samples),
                samples,
                uses: 0,
            });
        }
        tiles.sort_unstable_by_key(|t| t.total);
        // The darker match is visited first. The equally distant brighter match
        // has the lower source offset and must still be considered.
        assert_eq!(
            best_tile(96, &mut tiles, &guide, 5, 48, [0, 0]),
            Some((4 * 96 + 4) * 4)
        );
    }

    #[test]
    fn equally_good_donors_rotate_but_a_mismatched_tile_is_never_forced() {
        let tile = |x, value| {
            let mut samples = [0; 32];
            samples[..27].fill(value);
            Tile {
                x,
                y: 4,
                samples,
                total: total(&samples),
                uses: 0,
            }
        };
        // An unstable sort can put equal sums in reverse raster order.
        let mut tiles = [tile(12, 100), tile(4, 100), tile(20, 180)];
        let guide = [100; 5 * 5 * 4];
        for x in [4, 12, 4, 12] {
            assert_eq!(
                best_tile(24, &mut tiles, &guide, 5, 12 * 4, [0, 0]),
                Some((4 * 24 + x) * 4)
            );
        }
        assert_eq!(
            best_tile(24, &mut tiles[2..], &guide, 5, 12 * 4, [0, 0]),
            None
        );
        assert_eq!(tiles.map(|tile| tile.uses), [2, 2, 0]);
    }

    #[test]
    fn texture_follows_immediate_border_not_a_distant_shadow() {
        let target = PixelRect {
            x: 28,
            y: 28,
            width: 40,
            height: 40,
        };
        let mut data = Vec::new();
        for y in 0..96 {
            for x in 0..96 {
                let grain = ((x * 17 + y * 13 + x * y * 3) % 31) as u8;
                let shadow = (22..25).contains(&y) && (32..64).contains(&x);
                let value = if shadow { 36 } else { 114 } + grain;
                if (28..68).contains(&x) && (28..68).contains(&y) {
                    data.extend([0, 0, 255, 255]);
                } else {
                    data.extend([value, value, value, 255]);
                }
            }
        }
        let patch = inpaint_region(
            &Pixels::from(data),
            (96, 96),
            &MaskShape::Rect(target),
            InpaintEngine::Auto,
            || false,
        )
        .unwrap();
        let sample =
            |x: usize, y: usize| patch.pixels[((y + 3) * patch.rect.width + x + 3) * 4] as usize;
        let mut error = 0;
        let mut detail = 0;
        for y in 0..40 {
            for x in 0..40 {
                let value = sample(x, y);
                error += value.abs_diff(129);
                if x > 0 && y > 0 {
                    detail += value.abs_diff(sample(x - 1, y)) + value.abs_diff(sample(x, y - 1));
                }
            }
        }
        assert!(error < 40 * 40 * 13, "shadow leaked into texture: {error}");
        assert!(detail > 2 * 39 * 39 * 3, "lost grain: {detail}");
    }
}
