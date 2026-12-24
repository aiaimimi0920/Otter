//! Continue sloping edges through small opaque rectangular erasures using
//! only known border samples, never masked source colours.
use super::{pixels, InpaintError, PixelRect};

const LIMIT: usize = 128;
type Sample = [u8; 3];

fn distance(a: Sample, b: Sample) -> usize {
    (0..3).map(|i| usize::from(a[i].abs_diff(b[i]))).sum()
}

struct Profile {
    near: Vec<Sample>,
    far: Vec<Sample>,
    path: Vec<(usize, usize)>,
    cost: usize,
    across: usize,
    along: usize,
    span: usize,
}

impl Profile {
    fn fit(
        buf: &[u8],
        origin: usize,
        span: usize,
        len: usize,
        across: usize,
        along: usize,
    ) -> Self {
        let sample = |start: usize| -> Vec<Sample> {
            (0..len)
                .map(|j| {
                    let i = start + j * along;
                    [buf[i], buf[i + 1], buf[i + 2]]
                })
                .collect()
        };
        let near = sample(origin - across);
        let far = sample(origin + span * across);
        // A skip permits a perspective change. Penalize both skips and drift so
        // flat runs cannot arbitrarily migrate to a different part of the patch.
        let mut prev = vec![0u8; len * len];
        let mut row = [usize::MAX / 2; LIMIT + 1];
        row[0] = 0;
        for i in 0..len {
            let mut diag = row[0];
            row[0] = usize::MAX / 2;
            for j in 0..len {
                let best = (diag, 0).min((row[j] + 52, 1)).min((row[j + 1] + 52, 2));
                diag = row[j + 1];
                row[j + 1] = best.0 + 2 * distance(near[i], far[j]) + 3 * i.abs_diff(j);
                prev[i * len + j] = best.1;
            }
        }
        let mut path = Vec::with_capacity(2 * len);
        let (mut i, mut j) = (len - 1, len - 1);
        loop {
            path.push((i, j));
            if i == 0 && j == 0 {
                break;
            }
            let step = prev[i * len + j];
            i -= usize::from(step != 1);
            j -= usize::from(step != 2);
        }
        path.reverse();
        Self {
            near,
            far,
            path,
            cost: row[len] / (2 * len),
            across,
            along,
            span,
        }
    }

    fn reliable(&self, other: &Self, buf: &[u8], origin: usize, textured: bool) -> bool {
        // Avoid smearing unrelated UI text across a panel. Both profiles need
        // substantial variation and one axis must be a distinctly better match.
        self.cost * 4 < other.cost * 3
            && [
                (&self.near, origin - 2 * self.across),
                (&self.far, origin + (self.span + 1) * self.across),
            ]
            .into_iter()
            .all(|(edge, start)| {
                let mean = std::array::from_fn(|c| {
                    (edge.iter().map(|p| p[c] as usize).sum::<usize>() / edge.len()) as u8
                });
                let contrast: usize = edge.iter().map(|&p| distance(p, mean)).sum();
                // An isolated stroke touching only the inner border is not evidence
                // of a continuing edge. Also leave smooth gradients to the field fit.
                let noise: usize = edge
                    .iter()
                    .enumerate()
                    .map(|(j, &p)| {
                        let i = start + j * self.along;
                        distance(p, [buf[i], buf[i + 1], buf[i + 2]])
                    })
                    .sum();
                let variation: usize = edge.windows(2).map(|p| distance(p[0], p[1])).sum();
                contrast > edge.len() * self.cost.max(30)
                    && contrast > noise * 2
                    && (variation * edge.len() < contrast * 14 || textured)
                    && edge.windows(2).any(|p| distance(p[0], p[1]) > 20)
            })
    }

    fn render(&self, out: &mut [u8], origin: usize, textured: bool) {
        let den = self.span + 1;
        for u in 1..den {
            let mix = |a, b| a * (den - u) + b * u;
            let pos = |k: usize| {
                let (a, b) = self.path[k];
                mix(a, b)
            };
            let mut k = 1;
            for v in 0..self.near.len() {
                // The monotone path advances at least one endpoint on each step.
                while pos(k) < v * den {
                    k += 1;
                }
                let (lo, hi) = (pos(k - 1), pos(k));
                let dst = origin + (u - 1) * self.across + v * self.along;
                for c in 0..3 {
                    let value = |(i, j): (usize, usize)| {
                        mix(self.near[i][c] as usize, self.far[j][c] as usize)
                    };
                    let rgb = value(self.path[k - 1]) * (hi - v * den)
                        + value(self.path[k]) * (v * den - lo);
                    let scale = den * (hi - lo);
                    let mut value = (rgb + scale / 2) / scale;
                    // Oblique projections have no anchor along the other two
                    // sides. Feather only at those seams, never along the edge.
                    let d = v.min(self.near.len() - 1 - v);
                    if textured && d < 5 {
                        let known = if v == d {
                            dst - (d + 1) * self.along
                        } else {
                            dst + (d + 1) * self.along
                        };
                        let weight = (5 - d) * (5 - d);
                        value =
                            (value * (36 - weight) + out[known + c] as usize * weight + 18) / 36;
                    }
                    out[dst + c] = value as u8;
                }
            }
        }
    }
}

/// True only when the guide now contains a supported directional projection.
pub(super) fn continue_edges(
    out: &mut [u8],
    rect: PixelRect,
    target: PixelRect,
    textured: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<bool, InpaintError> {
    let (w, h) = (target.width, target.height);
    if !(12..=LIMIT).contains(&w)
        || !(12..=LIMIT).contains(&h)
        || target.x - rect.x < 2
        || target.y - rect.y < 2
        || rect.right() - target.right() < 2
        || rect.bottom() - target.bottom() < 2
        || out.chunks_exact(4).any(|p| p[3] != 255)
    {
        return Ok(false);
    }
    if cancelled() {
        return Err(InpaintError::Cancelled);
    }
    let max = w.max(h);
    let _lease = pixels::reserve(max * max + (w + h) * (6 + 4 * size_of::<usize>()))
        .ok_or(InpaintError::Budget)?;
    let pitch = rect.width * 4;
    let origin = (target.y - rect.y) * pitch + (target.x - rect.x) * 4;
    let horizontal = Profile::fit(out, origin, w, h, 4, pitch);
    let vertical = Profile::fit(out, origin, h, w, pitch, 4);
    if horizontal.reliable(&vertical, out, origin, textured) {
        horizontal.render(out, origin, textured);
    } else if vertical.reliable(&horizontal, out, origin, textured) {
        vertical.render(out, origin, textured);
    } else {
        return Ok(false);
    }
    Ok(true)
}

// A line may enter and leave through adjacent sides, where the opposing
// profiles above have no match. Work in a transposable coordinate system:
// u goes from 0 to span, v from 0 to len, including the known perimeter.
#[derive(Clone, Copy)]
struct Slant {
    span: i32,
    len: i32,
    across: usize,
    along: usize,
    drift: i32,
}

impl Slant {
    // Project a virtual intercept onto the first real border it hits.
    fn endpoint(self, v: i32, far: bool) -> (i32, usize) {
        let side = v.clamp(0, self.len);
        let inset = if v == side {
            0
        } else {
            // A parallel line cannot leave its face, so drift is nonzero here.
            let slope = self.drift.abs();
            ((side - v).abs() * self.span + slope / 2) / slope
        };
        let u = if far { self.span - inset } else { inset };
        (u, u as usize * self.across + side as usize * self.along)
    }

    fn score(self, src: &[u8], mean: [usize; 3]) -> (usize, usize) {
        let (mut sum, mut contrast, mut count) = (0, 0, 0);
        for v in -self.drift.max(0)..=self.len - self.drift.min(0) {
            let (l, a) = self.endpoint(v, false);
            let (r, b) = self.endpoint(v + self.drift, true);
            // A short chord across a corner represents fewer unknown pixels.
            let weight = (r - l).max(0) as usize;
            count += weight;
            for c in 0..3 {
                let (x, y) = (src[a + c] as usize, src[b + c] as usize);
                sum += weight * x.abs_diff(y);
                contrast += weight * (x + y).abs_diff(2 * mean[c]);
            }
        }
        // Similar flat endpoints can otherwise beat a band crossing the other
        // faces. Reward contrast shared by both ends, not a single bright end.
        // The floor limits the influence of noise in low-contrast regions.
        let rank = sum * 256 / (128 * count + contrast);
        (rank, (sum + count / 2) / count)
    }

    fn sample(self, src: &[u8], u: i32, v: i32) -> [i32; 3] {
        let (l, a) = self.endpoint(v, false);
        let (r, b) = self.endpoint(v + self.drift, true);
        let n = (r - l).max(1);
        let weight = (u - l).clamp(0, n) * 256 / n;
        std::array::from_fn(|c| {
            ((256 - weight) * i32::from(src[a + c]) + weight * i32::from(src[b + c]) + 128) / 256
        })
    }

    fn render(self, out: &mut [u8], cap: i32) {
        for u in 1..self.span {
            // Adjacent pixels share one ray. The fractional shift is constant
            // for this whole scanline, including when the slope is negative.
            let shift = -u * self.drift;
            let start = shift.div_euclid(self.span) + 1;
            let frac = shift.rem_euclid(self.span) * 256 / self.span;
            let mut prev = self.sample(out, u, start);
            for v in 1..self.len {
                let next = self.sample(out, u, start + v);
                let dst = u as usize * self.across + v as usize * self.along;
                // Keep the relaxed guide at weakly supported lateral seams.
                let depth = v.min(self.len - v).min(7);
                for c in 0..3 {
                    let estimate = (prev[c] * (256 - frac) + next[c] * frac + 128) / 256;
                    let base = i32::from(out[dst + c]);
                    out[dst + c] = (base + (estimate - base).clamp(-cap, cap) * depth / 8) as u8;
                }
                prev = next;
            }
        }
    }
}

/// Refine a textured guide only if no opposing profile was reliable. `out`
/// begins at the known top-left corner. Both dimensions are bounded by 96.
pub(super) fn refine_texture(out: &mut [u8], pitch: usize, w: usize, h: usize) {
    let mean = std::array::from_fn(|c| {
        let mut sum = 0;
        for x in 1..=w {
            sum += out[x * 4 + c] as usize + out[(h + 1) * pitch + x * 4 + c] as usize;
        }
        for y in 1..=h {
            sum += out[y * pitch + c] as usize + out[y * pitch + (w + 1) * 4 + c] as usize;
        }
        sum / (2 * (w + h))
    });
    let mut winner = None;
    let mut best = (usize::MAX, usize::MAX);
    let (mut worst, mut total, mut count) = (0, 0, 0);
    for (span, len, across, along) in [(w + 1, h + 1, 4, pitch), (h + 1, w + 1, pitch, 4)] {
        let span = span as i32;
        // Include both exact axes even when the coarse grid straddles zero.
        for drift in (-span..=span)
            .step_by(3)
            .chain((span % 3 != 0).then_some(0))
        {
            let line = Slant {
                span,
                len: len as i32,
                across,
                along,
                drift,
            };
            let score = line.score(out, mean);
            worst = worst.max(score.1);
            total += score.1;
            count += 1;
            if score < best {
                best = score;
                winner = Some(line);
            }
        }
    }
    // Reject flat or directionless texture before refining the winning slope.
    if worst < 48 || best.1 * 5 * count > total * 4 {
        return;
    }
    let mut line = winner.expect("both axes searched");
    let d = line.drift;
    for drift in [d - 2, d - 1, d + 1, d + 2] {
        if drift.abs() <= line.span {
            let alt = Slant { drift, ..line };
            let score = alt.score(out, mean);
            if score < best {
                line = alt;
                best = score;
            }
        }
    }
    // Require a third less disagreement than a typical direction. Limit
    // colour shifts more tightly as the absolute mismatch grows.
    let cost = best.1;
    if cost <= 78 && cost * 3 * count <= total * 2 {
        // An axis-aligned band has two full supporting faces and no clipped rays.
        let cap = if line.drift == 0 {
            80
        } else {
            100 - cost as i32
        };
        line.render(out, cap);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        composite_patch, inpaint_region, InpaintEngine, MaskShape, PixelRect, Pixels,
    };

    #[test]
    fn similar_flat_borders_do_not_overwrite_a_crossing_band() {
        let mut pixels = vec![150; 50 * 50 * 4];
        for x in 0..50 {
            pixels[(49 * 50 + x) * 4..][..3].fill(165);
        }
        for y in 1..49 {
            let band = (12..32).contains(&y);
            pixels[y * 200..][..3].fill(if band { 55 } else { 148 });
            pixels[y * 200 + 196..][..3].fill(if band { 85 } else { 163 });
        }
        super::refine_texture(&mut pixels, 200, 48, 48);
        assert!(pixels[(21 * 50 + 25) * 4] < 100, "crossing band lost");
        assert!(
            pixels[(38 * 50 + 25) * 4] >= 145,
            "band leaked into background"
        );
    }

    #[test]
    fn clipped_rays_only_sample_the_perimeter_on_thin_selections() {
        for (span, len) in [(97, 17), (17, 97)] {
            let pitch = (span as usize + 1) * 4;
            let mut known = vec![45; pitch * (len as usize + 1)];
            for y in 1..len as usize {
                known[y * pitch + 4..(y + 1) * pitch - 4].fill(200);
            }
            for drift in -span..=span {
                let line = super::Slant {
                    span,
                    len,
                    across: 4,
                    along: pitch,
                    drift,
                };
                assert_eq!(line.score(&known, [45; 3]), (0, 0));
                for u in 1..span {
                    let start = (-u * drift).div_euclid(span) + 1;
                    for v in start..start + len {
                        assert_eq!(
                            line.sample(&known, u, v),
                            [45; 3],
                            "{span}/{len}/{drift}/{u}/{v}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn diagonal_texture_crossing_adjacent_sides_survives_erasure() {
        let target = PixelRect {
            x: 28,
            y: 28,
            width: 40,
            height: 40,
        };
        for flip in [false, true] {
            let mut data = Vec::new();
            for y in 0..96 {
                for x in 0..96 {
                    let u = if flip { 95 - x } else { x };
                    let grain = ((u * 17 + y * 13 + u * y * 3) % 23) as u8;
                    let value = if u + y < 90 { 60 } else { 168 } + grain;
                    data.extend([value, value, value, 255]);
                }
            }
            let clean = data.clone();
            for y in 28..68 {
                for x in 28..68 {
                    let i = (y * 96 + x) * 4;
                    data[i..i + 3].copy_from_slice(&[0, 0, 255]);
                }
            }
            let patch = inpaint_region(
                &Pixels::from(data.clone()),
                (96, 96),
                &MaskShape::Rect(target),
                InpaintEngine::Auto,
                || false,
            )
            .unwrap();
            composite_patch(&mut data, 96, &patch);
            let misses = data
                .chunks_exact(4)
                .zip(clean.chunks_exact(4))
                .filter(|(a, b)| (a[0] < 125) != (b[0] < 125))
                .count();
            assert!(misses < 80, "flip={flip}: {misses} pixels on wrong side");
        }
    }
}
