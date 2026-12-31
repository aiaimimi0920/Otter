//! Sample a bounded exterior ring and fit a Coons background in straight RGB.
use crate::translation_block_layout::PixelRect;
use std::sync::LazyLock;

#[path = "translation_ocr_ink_fit.rs"]
pub mod ocr;

pub type Rgb = [u8; 3];
pub(crate) const INK_DISTANCE: u16 = 56;
const RING: usize = 3;
const PHOTO_GRADIENT: f32 = 42.0;
const CONTRAST_TARGET: f32 = 4.8;
const DARK: Rgb = [15, 23, 42];
const LIGHT: Rgb = [248, 250, 252];

static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let s = i as f32 / 255.;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    })
});

pub fn contrast(foreground: Rgb, background: Rgb) -> f32 {
    let a = luminance(foreground);
    let b = luminance(background);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn luminance([r, g, b]: Rgb) -> f32 {
    0.2126 * LINEAR[r as usize] + 0.7152 * LINEAR[g as usize] + 0.0722 * LINEAR[b as usize]
}

pub(crate) fn calibrate(ink: Rgb, background: Rgb) -> Rgb {
    if contrast(ink, background) >= 4.5 {
        return ink;
    }
    let best = |dark, light| {
        if contrast(dark, background) >= contrast(light, background) {
            dark
        } else {
            light
        }
    };
    let toned = best(DARK, LIGHT);
    let goal = if contrast(toned, background) >= CONTRAST_TARGET {
        toned
    } else {
        best([0; 3], [255; 3])
    };
    let required = contrast(goal, background).min(CONTRAST_TARGET);
    let (mut lo, mut hi) = (0, 256);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if contrast(mix(ink, goal, mid), background) >= required {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    mix(ink, goal, hi)
}

#[inline]
pub(crate) fn mix(a: Rgb, b: Rgb, weight: u16) -> Rgb {
    std::array::from_fn(|c| {
        ((a[c] as u16 * (256 - weight) + b[c] as u16 * weight + 128) / 256) as u8
    })
}

#[inline]
pub(crate) fn read(pixels: &[u8], width: usize, x: usize, y: usize) -> Rgb {
    let i = (y * width + x) * 4;
    straight(&pixels[i..i + 4])
}

#[inline]
pub(crate) fn straight(bgra: &[u8]) -> Rgb {
    let a = bgra[3] as u16;
    let rgb = [bgra[2], bgra[1], bgra[0]];
    match a {
        255 => rgb,
        0 => [0; 3],
        _ => rgb.map(|v| ((v as u16 * 255 + a / 2) / a).min(255) as u8),
    }
}

pub(crate) fn ink_distance(a: Rgb, b: Rgb) -> u16 {
    2 * a[0].abs_diff(b[0]) as u16 + 3 * a[1].abs_diff(b[1]) as u16 + 2 * a[2].abs_diff(b[2]) as u16
}

pub(crate) fn lightness([r, g, b]: Rgb) -> usize {
    (54 * r as usize + 183 * g as usize + 19 * b as usize) >> 8
}

pub(crate) struct Field {
    edges: [Vec<Rgb>; 4],
    corners: [Rgb; 4],
    axes: [(f32, f32); 2],
    pub(crate) photographic: bool,
}

impl Field {
    pub(crate) fn sample(pixels: &[u8], size: (usize, usize), r: PixelRect) -> Self {
        let (w, h) = size;
        let (x, y, right, bottom) = (r.x, r.y, r.right(), r.bottom());
        let exterior = |axis: usize, far: usize, size: usize| {
            [
                (axis.saturating_sub(RING)..axis).collect::<Vec<_>>(),
                (far..far.saturating_add(RING).min(size)).collect(),
            ]
        };
        let xs = exterior(x, right, w);
        let ys = exterior(y, bottom, h);
        let missing_side = xs.iter().chain(&ys).any(Vec::is_empty);
        let bands = |mut samples: [Vec<_>; 2], nearest| {
            for (band, edge) in samples.iter_mut().zip(nearest) {
                if band.is_empty() {
                    band.push(edge);
                }
            }
            samples
        };
        let xs = bands(xs, [x, right - 1]);
        let ys = bands(ys, [y, bottom - 1]);
        let mean = |a: &[usize]| (a[0] + a[a.len() - 1]) as f32 * 0.5;
        let axis = |a: &[Vec<usize>; 2]| {
            let start = mean(&a[0]);
            (start, (mean(&a[1]) - start).max(1.).recip())
        };
        let mut gradient = (0u64, 0u64);
        let mut edge = |start, end, band: &[usize], horizontal| {
            // Measure individual ring rows, not their average (which can erase texture).
            let mut previous = [None; RING];
            (start..end)
                .map(|i| {
                    average(band.iter().zip(&mut previous).map(|(&b, last)| {
                        let next = if horizontal {
                            read(pixels, w, i, b)
                        } else {
                            read(pixels, w, b, i)
                        };
                        if let Some(old) = last.replace(next) {
                            gradient.0 += (ink_distance(next, old) as u64).pow(2);
                            gradient.1 += 1;
                        }
                        next
                    }))
                })
                .collect()
        };
        let edges = [
            edge(x, right, &ys[0], true),
            edge(x, right, &ys[1], true),
            edge(y, bottom, &xs[0], false),
            edge(y, bottom, &xs[1], false),
        ];
        let corners = std::array::from_fn(|i| {
            average(
                xs[i % 2]
                    .iter()
                    .flat_map(|&a| ys[i / 2].iter().map(move |&b| read(pixels, w, a, b))),
            )
        });
        let limit = (PHOTO_GRADIENT * 7.).powi(2) as u64;
        Self {
            edges,
            corners,
            axes: [axis(&xs), axis(&ys)],
            photographic: missing_side || gradient.0 > gradient.1 * limit,
        }
    }

    /// An adjacent word can land in the outer two samples of an OCR side band.
    /// Trust the nearest empty column only on a flat, continuous paper field.
    pub(crate) fn exclude_neighbor_ink(&mut self, pixels: &[u8], w: usize, r: PixelRect) {
        let paper = self.corners[0];
        if self.photographic
            || r.height > 52
            || self.corners != [paper; 4]
            || self.edges[..2].iter().flatten().any(|&rgb| rgb != paper)
        {
            return;
        }
        // Missing exterior columns always select the photographic path.
        for (side, col) in self.edges[2..].iter_mut().zip([r.x - 1, r.right()]) {
            if side.iter().any(|&rgb| rgb != paper)
                && (r.y..r.bottom()).all(|row| {
                    let i = (row * w + col) * 4;
                    pixels[i + 3] == 255 && straight(&pixels[i..i + 4]) == paper
                })
            {
                side.fill(paper);
            }
        }
    }

    // Equal corners alone do not exclude a gradient or ink along an edge.
    pub(crate) fn is_solid(&self, paper: Rgb) -> bool {
        self.corners == [paper; 4] && self.edges.iter().flatten().all(|&rgb| rgb == paper)
    }

    #[inline]
    pub(crate) fn row(&self, r: PixelRect, y: usize) -> impl Iterator<Item = Rgb> + '_ {
        // Keep subpixel precision in the axis step; bound the inner Coons products to i32.
        const Q: i32 = 1 << 14;
        const STEP: i32 = 1 << 25;
        let [top, bottom, left, right] = &self.edges;
        let v = (((r.y + y) as f32 - self.axes[1].0) * self.axes[1].1 * Q as f32) as i32;
        let blend = move |a: u8, b: u8| i32::from(a) * Q + (i32::from(b) - i32::from(a)) * v;
        let [nw, ne, sw, se] = self.corners;
        let l: [i32; 3] = std::array::from_fn(|c| i32::from(left[y][c]) * Q - blend(nw[c], sw[c]));
        let d: [i32; 3] =
            std::array::from_fn(|c| i32::from(right[y][c]) * Q - blend(ne[c], se[c]) - l[c]);
        let (x0, dx) = self.axes[0];
        let start = ((r.x as f32 - x0) * dx * STEP as f32) as i32;
        let step = (dx * STEP as f32 + 0.5) as i32;
        top.iter().zip(bottom).enumerate().map(move |(x, (t, b))| {
            let u = (start + x as i32 * step) >> 17;
            std::array::from_fn(|c| {
                let correction = ((d[c] >> 6) * u) >> 2;
                ((blend(t[c], b[c]) + l[c] + correction + Q / 2) >> 14).clamp(0, 255) as u8
            })
        })
    }

    pub(crate) fn tint(&self) -> Rgb {
        average(self.corners.into_iter())
    }
}

pub(crate) fn average(pixels: impl Iterator<Item = Rgb>) -> Rgb {
    let (sum, count) = pixels.fold(([0u32; 3], 0), |(sum, n), p| {
        (std::array::from_fn(|c| sum[c] + u32::from(p[c])), n + 1)
    });
    sum.map(|s| ((s + count / 2) / count) as u8)
}
