//! Restore local detail on textured backgrounds. A guide from the field/edge
//! fit controls colour and structure; donor tiles are strictly outside the mask.
use super::{pixels, InpaintError, PixelRect};

const R: usize = 3;
const STEP: usize = 4;
const MARGIN: usize = 22;
const MAX_SIDE: usize = 96;
const MAX_COST: usize = 27 * 30 + 100;

// Reuse the same nine samples for every guide position. Coordinates come
// from the u32 canvas; retain raster order for deterministic tie breaking.
struct Tile {
    x: u32,
    y: u32,
    samples: [[u8; 3]; 9],
    totals: [u16; 3],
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
                    totals: row_totals(&samples),
                    samples,
                    uses: 0,
                });
            }
        }
    }
    tiles
}

fn signature(index: usize, width: usize) -> [usize; 9] {
    std::array::from_fn(|k| index + ((k / 3) * width + k % 3) * 8 - (width + 1) * 8)
}

fn samples(src: &[u8], mid: usize, width: usize) -> [[u8; 3]; 9] {
    signature(mid, width).map(|p| [src[p], src[p + 1], src[p + 2]])
}

fn row_totals(samples: &[[u8; 3]; 9]) -> [u16; 3] {
    std::array::from_fn(|k| {
        samples[k * 3..k * 3 + 3]
            .iter()
            .flatten()
            .map(|&v| u16::from(v))
            .sum()
    })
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
    let totals = row_totals(&sample);
    // Compute the expected source positions once per search, including
    // the original row wrap when the left neighbour was near the right edge.
    let expected = std::array::from_fn::<_, 2, _>(|k| {
        let pos = neighbors[k] / 4 + STEP * [1, width][k];
        (pos % width, pos / width)
    });
    let mut best = (MAX_COST + 1, None);
    for (index, tile) in tiles.iter().enumerate() {
        // A row's absolute sum difference cannot exceed the sum of its
        // absolute differences. Reject losers before scoring all 27 channels.
        let bound = (0..3)
            .map(|k| usize::from(tile.totals[k].abs_diff(totals[k])))
            .sum::<usize>();
        if bound >= best.0 {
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
        if bound + cost >= best.0 {
            continue;
        }
        // A single contiguous reduction can vectorize; 27 * 255 fits in u16.
        let left = tile.samples.as_flattened();
        let right = sample.as_flattened();
        cost += (0..27)
            .map(|c| u16::from(left[c].abs_diff(right[c])))
            .sum::<u16>() as usize;
        if cost < best.0 {
            best = (cost, Some((index, i)));
        }
    }
    let (index, offset) = best.1?;
    tiles[index].uses += 1;
    Some(offset)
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
    use super::{best_tile, row_totals, Tile};

    #[test]
    fn equally_good_donors_rotate_but_a_mismatched_tile_is_never_forced() {
        let tile = |x, value| {
            let samples = [[value; 3]; 9];
            Tile {
                x,
                y: 4,
                samples,
                totals: row_totals(&samples),
                uses: 0,
            }
        };
        let mut tiles = [tile(4, 100), tile(12, 100), tile(20, 180)];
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
