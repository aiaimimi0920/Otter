//! Recover uneven silhouettes on a dark band crossing a large textured erasure.
use super::{PixelRect, Projection, MARGIN, MAX_SIDE};

fn avg(values: &[i32]) -> i32 {
    values.iter().sum::<i32>() / values.len() as i32
}

fn light(pixel: &[u8]) -> i32 {
    (i32::from(pixel[0]) + i32::from(pixel[1]) + i32::from(pixel[2])) / 3
}

// Match both transitions independently near the winning global slope. One
// high-contrast edge or a pair of isolated strokes is not a filled band.
fn band(near: &[i32], far: &[i32], drift: i32) -> Option<[(usize, usize); 2]> {
    let mut best = [(0, 0, 0); 2];
    let mut deltas = [0; MAX_SIDE];
    let delta = |v: &[i32], i: usize| avg(&v[i..i + 4]) - avg(&v[i - 4..i]);
    for j in 4..=far.len() - 4 {
        deltas[j] = delta(far, j);
    }
    for i in 4..=near.len() - 4 {
        let a = delta(near, i);
        if a.abs() < 32 {
            continue;
        }
        let direction = usize::from(a > 0);
        let expected = i as i32 + drift;
        for j in (expected - 10).max(4)..=(expected + 10).min(far.len() as i32 - 4) {
            let score = a.abs().min(deltas[j as usize] * a.signum()) - (j - expected).abs() * 2;
            if score > best[direction].0 {
                best[direction] = (score, i, j as usize);
            }
        }
    }
    let [(p, i, j), (q, k, l)] = best;
    let dark = |side: &[i32], start: usize, end: usize| {
        end >= start + 16
            && avg(&side[start..end]) + 16
                <= avg(&side[start - 4..start]).min(avg(&side[end..end + 4]))
    };
    (p.min(q) >= 32 && dark(near, i, k) && dark(far, j, l)).then_some([(i, k), (j, l)])
}

struct Face {
    top: i32,
    bottom: i32,
    width: usize,
    offsets: [i32; MARGIN],
    sky: [[u8; 3]; MAX_SIDE],
    shade: [[u8; 3]; MAX_SIDE],
}

impl Face {
    // Mirror the measured silhouette, not the source pixels. Smooth before
    // extending it at 3:2 scale so a noisy leaf does not become a sharp spike.
    fn shift(&self, distance: usize) -> i32 {
        let at = |z: usize| self.offsets[self.width.abs_diff(z % (2 * self.width))];
        let z = self.width + distance * 2 / 3;
        (at(z - 1) + 2 * at(z) + at(z + 1)) / 4
    }

    fn color(&self, v: i32, height: i32) -> [u8; 3] {
        if v < 0 {
            self.sky[(self.top + v.min(-4)).max(0) as usize]
        } else {
            self.shade[(self.top + v * (self.bottom - self.top) / height) as usize]
        }
    }
}

pub(super) fn refine(
    src: &[u8],
    size: (usize, usize),
    out: &mut [u8],
    rect: PixelRect,
    t: PixelRect,
    (axis, drift): (Projection, i32),
) {
    let origin = ((t.y - rect.y) * rect.width + t.x - rect.x) * 4;
    // u spans the erasure; v runs along its supporting faces. Distances
    // outside are always unsigned and clipped to the existing donor margin.
    let (span, len, x, limit, across, along, su, sv) = match axis {
        Projection::Horizontal => (
            t.width,
            t.height,
            t.x,
            size.0,
            4,
            4 * rect.width,
            4,
            4 * size.0,
        ),
        Projection::Vertical => (
            t.height,
            t.width,
            t.y,
            size.1,
            4 * rect.width,
            4,
            4 * size.0,
            4,
        ),
    };
    let widths = [
        (x - 1).min(MARGIN - 1),
        (limit - x - span - 1).min(MARGIN - 1),
    ];
    if len < 24 || widths.iter().any(|&n| n < 10) {
        return;
    }
    let start = (t.y * size.0 + t.x) * 4;
    let pixel = |side: usize, z: usize, v: usize| {
        let base = if side == 0 {
            start - (z + 1) * su
        } else {
            start + (span + z) * su
        };
        &src[base + v * sv..][..4]
    };
    let mut levels = [[0; MAX_SIDE]; 2];
    for (side, values) in levels.iter_mut().enumerate() {
        for (v, value) in values[..len].iter_mut().enumerate() {
            *value = light(pixel(side, 0, v));
        }
    }
    let Some(ends) = band(&levels[0][..len], &levels[1][..len], drift) else {
        return;
    };
    let den = (span + 1) as i32;
    let slope = ends[1].0 as i32 - ends[0].0 as i32;
    let face = |side: usize| -> Option<Face> {
        let (top, bottom) = ends[side];
        let width = widths[side];
        let middle = avg(&levels[side][top - 4..top + 4]);
        let mut offsets = [0; MARGIN];
        let mut supported = 0;
        let direction = if side == 0 { -1 } else { 1 };
        for (z, offset) in offsets.iter_mut().enumerate().take(width + 1).skip(1) {
            let center = top as i32 + (slope * direction * z as i32 + den / 2).div_euclid(den);
            // The maximum accumulated light above the threshold gives the
            // best bright-to-dark split; clip outlier influence per pixel.
            let (mut sum, mut best) = (0, 0);
            for v in -10..10 {
                let p = pixel(side, z, (center + v).clamp(0, len as i32 - 1) as usize);
                if p[3] != 255 {
                    return None;
                }
                sum += (light(p) - middle).clamp(-32, 32);
                if sum > best {
                    best = sum;
                    *offset = (v + 1).clamp(-9, 9);
                }
            }
            // Require evidence on both sides of the split. A solid sky
            // column alone would put the transition at the search limit.
            if best >= 48 && best - sum >= 48 {
                supported += 1;
            }
        }
        let observed = &offsets[1..=width];
        if supported * 3 < width || observed.iter().max()? - observed.iter().min()? < 4 {
            return None;
        }
        // Only the three immediate exterior columns contribute colour.
        let mut sky = [[0; 3]; MAX_SIDE];
        let mut shade = sky;
        for v in 0..len {
            if (0..3).any(|z| pixel(side, z, v)[3] != 255) {
                return None;
            }
            sky[v].copy_from_slice(&pixel(side, 0, v)[..3]);
        }
        for v in top..bottom {
            shade[v] = std::array::from_fn(|c| {
                let channel = |z, j| u16::from(pixel(side, z, j)[c]);
                ((0..3)
                    .map(|z| (channel(z, v - 1) + 2 * channel(z, v) + channel(z, v + 1)) / 4)
                    .sum::<u16>()
                    / 3) as u8
            });
        }
        Some(Face {
            top: top as i32,
            bottom: bottom as i32,
            width,
            offsets,
            sky,
            shade,
        })
    };
    let Some(left) = face(0) else {
        return;
    };
    let Some(right) = face(1) else {
        return;
    };
    for u in 1..den {
        let mix = |a: i32, b: i32| (a * (den - u) + b * u) / den;
        let shift = mix(left.shift(u as usize), right.shift((den - u) as usize));
        // Keep the fitted line as the baseline; only the measured relief
        // displaces it. The lower transition stays anchored to both faces.
        let top = mix(left.top, right.top) + shift * 3 / 2;
        let height = mix(left.bottom, right.bottom) - top;
        if height < 4 {
            continue;
        }
        for v in (-10).max(-top)..height {
            let row = top + v;
            let dst = origin + (u - 1) as usize * across + row as usize * along;
            let weight = (11 + v).min(8).min(height - v)
                * (u.min(den - u) - 1).min(6)
                * row.min(len as i32 - 1 - row).min(5);
            let a = left.color(v, height);
            let b = right.color(v, height);
            for c in 0..3 {
                let base = i32::from(out[dst + c]);
                let mut expected = mix(i32::from(a[c]), i32::from(b[c]));
                if v < 0 {
                    expected = expected.max(base);
                } else if v * 3 < height * 2 {
                    expected = expected.min(base);
                }
                out[dst + c] = (base + (expected - base) * weight / 256) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 168;
    const MASK: PixelRect = PixelRect {
        x: 24,
        y: 24,
        width: 120,
        height: 120,
    };

    fn index(u: usize, v: usize, transpose: bool) -> usize {
        if transpose {
            (u * SIDE + v) * 4
        } else {
            (v * SIDE + u) * 4
        }
    }

    fn render(case: &str, transpose: bool, ink: u8) -> Vec<u8> {
        let mut src = vec![255; SIDE * SIDE * 4];
        for u in 0..SIDE {
            let far = u >= MASK.right();
            let distance = if far {
                u - MASK.right()
            } else {
                23usize.saturating_sub(u)
            };
            let slope = (u * 12 + 60) / 121;
            let rise = if case == "flat" { 0 } else { distance % 12 };
            for v in 0..SIDE {
                let inside = (24..144).contains(&u) && (24..144).contains(&v);
                let band = v >= 52 + slope + rise && (case == "single" || v < 99 + slope);
                let level = if inside {
                    ink
                } else if band && !(far && case == "missing") && !(case == "sparse" && distance > 3)
                {
                    46
                } else {
                    190
                };
                let i = index(u, v, transpose);
                src[i..i + 3].fill(level);
            }
        }
        if case == "alpha" {
            src[index(153, 67, transpose) + 3] = 254;
        }
        let mut out = vec![145; src.len()];
        let axis = if transpose {
            Projection::Vertical
        } else {
            Projection::Horizontal
        };
        let rect = PixelRect {
            x: 0,
            y: 0,
            width: SIDE,
            height: SIDE,
        };
        refine(&src, (SIDE, SIDE), &mut out, rect, MASK, (axis, 12));
        out
    }

    #[test]
    fn uneven_band_tracks_both_axes_without_copying_mask_or_touching_halo() {
        for transpose in [false, true] {
            let result = render("uneven", transpose, 0);
            assert_eq!(result, render("uneven", transpose, 255));
            let mut levels = Vec::new();
            for u in 36..132 {
                let at = |v| result[index(u, v, transpose)];
                assert!(at(85) < 80, "lost dark interior at {u}");
                let top = (42..85).find(|&v| at(v) < 110).unwrap();
                levels.push(top - (u * 12 + 60) / 121);
            }
            assert!(levels.iter().max().unwrap() - levels.iter().min().unwrap() >= 5);
            for (i, px) in result.chunks_exact(4).enumerate() {
                assert_eq!(px[3], 145);
                if !(24..144).contains(&(i % SIDE)) || !(24..144).contains(&(i / SIDE)) {
                    assert_eq!(px, [145; 4]);
                }
            }
        }
    }

    #[test]
    fn unsupported_silhouettes_leave_the_entire_guide_untouched() {
        for case in ["flat", "single", "missing", "alpha", "sparse"] {
            assert!(render(case, false, 0).iter().all(|&v| v == 145), "{case}");
        }
    }
}
