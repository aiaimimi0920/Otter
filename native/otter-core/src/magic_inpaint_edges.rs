//! Continue sloping edges through small opaque rectangular erasures using
//! only known border samples, never masked source colours.
use super::{pixels, InpaintError, PixelRect};

pub(super) const LIMIT: usize = 128;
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

// Exclusive matching cost limit: contrast > len * cost. Rejecting both axes
// here avoids two quadratic path searches on smooth or unrelated borders.
fn support(
    buf: &[u8],
    inner: usize,
    outer: usize,
    along: usize,
    len: usize,
    textured: bool,
) -> usize {
    let sample = |i| [buf[i], buf[i + 1], buf[i + 2]];
    let mut sum = [0usize; 3];
    let (mut variation, mut peak, mut noise) = (0, 0, 0);
    let mut prev = sample(inner);
    for j in 0..len {
        let p = sample(inner + j * along);
        let delta = distance(prev, p);
        variation += delta;
        peak = peak.max(delta);
        noise += distance(p, sample(outer + j * along));
        for c in 0..3 {
            sum[c] += p[c] as usize;
        }
        prev = p;
    }
    if peak <= 20 {
        return 0;
    }
    let mean = sum.map(|v| (v / len) as u8);
    let contrast: usize = (0..len)
        .map(|j| distance(sample(inner + j * along), mean))
        .sum();
    // An isolated stroke on the inner border alone does not support a crossing.
    if contrast <= len * 30
        || contrast <= noise * 2
        || (!textured && variation * len >= contrast * 14)
    {
        return 0;
    }
    contrast.div_ceil(len)
}

/// Only the selected pair of faces can support later fine-line restoration.
pub(super) enum Projection {
    Horizontal,
    Vertical,
}

pub(super) fn continue_edges(
    out: &mut [u8],
    rect: PixelRect,
    target: PixelRect,
    textured: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Projection>, InpaintError> {
    let (w, h) = (target.width, target.height);
    // Texture eligibility already checked every alpha in this patch.
    if !(12..=LIMIT).contains(&w)
        || !(12..=LIMIT).contains(&h)
        || target.x - rect.x < 2
        || target.y - rect.y < 2
        || rect.right() - target.right() < 2
        || rect.bottom() - target.bottom() < 2
        || (!textured && out.chunks_exact(4).any(|p| p[3] != 255))
    {
        return Ok(None);
    }
    if cancelled() {
        return Err(InpaintError::Cancelled);
    }
    let pitch = rect.width * 4;
    let origin = (target.y - rect.y) * pitch + (target.x - rect.x) * 4;
    let limit = |span, len, across, along| {
        let near = support(
            out,
            origin - across,
            origin - 2 * across,
            along,
            len,
            textured,
        );
        if near == 0 {
            return 0;
        }
        let far = origin + span * across;
        near.min(support(out, far, far + across, along, len, textured))
    };
    let x_limit = limit(w, h, 4, pitch);
    let y_limit = limit(h, w, pitch, 4);
    if x_limit == 0 && y_limit == 0 {
        return Ok(None);
    }
    // Even when one candidate is ruled out its cost is still the reference
    // for deciding whether the other direction is distinct enough.
    let max = w.max(h);
    let _lease = pixels::reserve(max * max + (w + h) * (6 + 4 * size_of::<usize>()))
        .ok_or(InpaintError::Budget)?;
    let horizontal = Profile::fit(out, origin, w, h, 4, pitch);
    let vertical = Profile::fit(out, origin, h, w, pitch, 4);
    if horizontal.cost < x_limit && horizontal.cost * 4 < vertical.cost * 3 {
        horizontal.render(out, origin, textured);
        Ok(Some(Projection::Horizontal))
    } else if vertical.cost < y_limit && vertical.cost * 4 < horizontal.cost * 3 {
        vertical.render(out, origin, textured);
        Ok(Some(Projection::Vertical))
    } else {
        Ok(None)
    }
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

/// Refine a textured guide when no opposing profile was painted. `out`
/// begins at the known top-left corner. Both dimensions are bounded by LIMIT.
pub(super) fn refine_texture(
    out: &mut [u8],
    pitch: usize,
    w: usize,
    h: usize,
    crossing: Option<(Projection, i32)>,
) -> Option<(Projection, i32)> {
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
    if let Some((axis, drift)) = crossing {
        let (span, len, across, along) = match axis {
            Projection::Horizontal => (w, h, 4, pitch),
            Projection::Vertical => (h, w, pitch, 4),
        };
        // The paired edges bound drift to half a span (at least 80 px).
        let line = (drift - 10..=drift + 10)
            .map(|drift| Slant {
                span: span as i32 + 1,
                len: len as i32 + 1,
                across,
                along,
                drift,
            })
            .min_by_key(|line| line.score(out, mean))
            .expect("nonempty slope search");
        line.render(out, 120);
        return Some((axis, line.drift));
    }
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
        return None;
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
    // Longer chords accumulate more disagreement. Still require a quarter
    // less than a typical direction and cap the correction on weaker matches.
    let cost = best.1;
    let large = w.max(h) > super::texture::DENSE_SIDE;
    let supported = if large {
        cost <= 112 && cost * 4 * count <= total * 3
    } else {
        cost <= 78 && cost * 3 * count <= total * 2
    };
    if supported {
        // An axis-aligned band has two full supporting faces and no clipped rays.
        let cap = if large {
            (144 - cost as i32).min(80)
        } else if line.drift == 0 {
            80
        } else {
            100 - cost as i32
        };
        line.render(out, cap);
        let axis = if line.across == 4 {
            Projection::Horizontal
        } else {
            Projection::Vertical
        };
        return Some((axis, line.drift));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::{
        composite_patch, inpaint_region, InpaintEngine, MaskShape, PixelRect, Pixels,
    };

    #[test]
    fn support_keeps_the_strict_contrast_threshold_and_rejects_isolated_ink() {
        // Mean 120. Contrast is 3 * (12 * 20 + 1), so cost 60 still
        // qualifies, but 61 does not. A flat outer row invalidates the edge.
        let mut data = vec![120; 2 * 12 * 4];
        for x in 0..12 {
            let v = if x < 6 {
                100
            } else if x == 11 {
                141
            } else {
                140
            };
            data[x * 4..][..3].fill(v);
        }
        assert_eq!(super::support(&data, 0, 48, 4, 12, false), 0);
        data.copy_within(..48, 48);
        assert_eq!(super::support(&data, 0, 48, 4, 12, false), 61);
        data[44..47].fill(140);
        assert_eq!(super::support(&data, 0, 48, 4, 12, false), 60);
    }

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
        let _ = super::refine_texture(&mut pixels, 200, 48, 48, None);
        assert!(pixels[(21 * 50 + 25) * 4] < 100, "crossing band lost");
        assert!(
            pixels[(38 * 50 + 25) * 4] >= 145,
            "band leaked into background"
        );
    }

    #[test]
    fn clipped_rays_only_sample_the_perimeter_on_thin_selections() {
        for (span, len) in [(97, 17), (17, 97), (129, 17), (17, 129)] {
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
        for side in [40, 97, 128] {
            for flip in [false, true] {
                check_diagonal(side, flip);
            }
        }
    }

    fn check_diagonal(side: usize, flip: bool) {
        let width = side + 56;
        let target = PixelRect {
            x: 28,
            y: 28,
            width: side,
            height: side,
        };
        let mut data = Vec::new();
        for y in 0..width {
            for x in 0..width {
                let u = if flip { width - 1 - x } else { x };
                let grain = ((u * 17 + y * 13 + u * y * 3) % 23) as u8;
                let value = if u + y < width - 6 { 60 } else { 168 } + grain;
                data.extend([value, value, value, 255]);
            }
        }
        let clean = data.clone();
        for y in target.y..target.bottom() {
            for x in target.x..target.right() {
                let i = (y * width + x) * 4;
                data[i..i + 3].copy_from_slice(&[0, 0, 255]);
            }
        }
        let patch = inpaint_region(
            &Pixels::from(data.clone()),
            (width as u32, width as u32),
            &MaskShape::Rect(target),
            InpaintEngine::Auto,
            || false,
        )
        .unwrap();
        composite_patch(&mut data, width, &patch);
        let misses = data
            .chunks_exact(4)
            .zip(clean.chunks_exact(4))
            .filter(|(a, b)| (a[0] < 125) != (b[0] < 125))
            .count();
        assert!(
            misses < 2 * side,
            "side={side} flip={flip}: {misses} pixels on wrong side"
        );
    }
}
