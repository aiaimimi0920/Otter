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
                tiles.push(Tile {
                    x: x as u32,
                    y: y as u32,
                    samples: samples(src, (y * size.0 + x) * 4, size.0),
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

fn best_tile(
    width: usize,
    tiles: &[Tile],
    guide: &[u8],
    pitch: usize,
    mid: usize,
    neighbors: [usize; 2],
) -> Option<usize> {
    let sample = samples(guide, mid, pitch);
    // Compute the expected source positions once per search, including
    // the original row wrap when the left neighbour was near the right edge.
    let expected = std::array::from_fn::<_, 2, _>(|k| {
        let pos = neighbors[k] / 4 + STEP * [1, width][k];
        (pos % width, pos / width)
    });
    let mut best = (MAX_COST + 1, None);
    for tile in tiles {
        let (x, y) = (tile.x as usize, tile.y as usize);
        let i = (y * width + x) * 4;
        let mut cost = 0;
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
        for (p, q) in tile.samples.iter().zip(&sample) {
            cost += (0..3).map(|c| p[c].abs_diff(q[c]) as usize).sum::<usize>();
            if cost >= best.0 {
                break;
            }
        }
        if cost < best.0 {
            best = (cost, Some(i));
        }
    }
    best.1
}

pub(super) fn restore(
    src: &[u8],
    size: (usize, usize),
    out: &mut [u8],
    rect: PixelRect,
    target: PixelRect,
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
    let tiles = donors(src, size, target, area);
    if tiles.is_empty() {
        return Ok(());
    }
    let mut sums = vec![[0u32; 4]; target.width * target.height];
    let origin = (target.y - rect.y) * rect.width + target.x - rect.x;
    let mut above = [0; MAX_SIDE];
    for y in (0..target.height).step_by(STEP) {
        let mut left = 0;
        if cancelled() {
            return Err(InpaintError::Cancelled);
        }
        for x in (0..target.width).step_by(STEP) {
            let mid = (origin + y * rect.width + x) * 4;
            let Some(from) = best_tile(size.0, &tiles, out, rect.width, mid, [left, above[x]])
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
            for (p, q) in signature(from, size.0)
                .into_iter()
                .zip(signature(mid, rect.width))
            {
                for c in 0..3 {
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
                        sum[c] += weight * (v + bias[c] / 15).clamp(0, 255) as u32;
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
        let i = (origin + k / target.width * rect.width + k % target.width) * 4;
        for c in 0..3 {
            let tile = (sum[c] + sum[3] / 2) / sum[3];
            let guide = u32::from(out[i + c]);
            // Limit colour drift when a matching tile only covers part of an edge.
            let weight = 80u32.saturating_sub(guide.abs_diff(tile)).clamp(10, 60);
            out[i + c] = ((tile * weight + guide * (80 - weight) + 40) / 80) as u8;
        }
    }
    Ok(())
}
