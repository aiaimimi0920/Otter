//! Continue sloping edges through small opaque rectangular erasures. Match the
//! two opposing *known* borders in order, without reading masked source colours.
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
