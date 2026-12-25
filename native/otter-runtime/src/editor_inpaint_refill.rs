//! Estimate one line of office text only on request. Never retain or recognize the erased content.
use super::*;
#[path = "editor_refill_grid.rs"]
mod grid;
#[path = "editor_text_sample.rs"]
mod sample;
pub use sample::sample_text_style;

#[derive(Debug, PartialEq)]
pub struct RefillHint {
    pub color: Color,
    pub font_size: f32,
    pub baseline: Point,
    /// Only override the saved annotation weight when peers support a full-width grid.
    pub grid_bold: Option<bool>,
}

impl Editor {
    /// The newest element must still be the original, untransformed repair. Never
    /// search backwards through later annotations, including privacy overlays.
    pub fn refill_hint(&self, source: &Pixels, size: (u32, u32)) -> Option<RefillHint> {
        let index = self.elements().len().checked_sub(1)?;
        let stroke = &self.elements()[index];
        let layer = stroke.inpaint.as_ref()?;
        let [patch] = layer.patches.as_slice() else {
            return None;
        };
        let p = patch.rect;
        let r = match &layer.spec {
            InpaintSpec::MagicEraser {
                mode: MagicEraserMode::Rect,
                rect: Some(r),
                ..
            } if stroke.points.as_slice()
                == [
                    Point {
                        x: r.x as f32,
                        y: r.y as f32,
                    },
                    Point {
                        x: r.right() as f32,
                        y: r.bottom() as f32,
                    },
                ] =>
            {
                *r
            }
            InpaintSpec::MagicEraser {
                mode: MagicEraserMode::Brush,
                rect: None,
                points,
                ..
            } if !points.is_empty()
                && points.len() == stroke.points.len()
                && points
                    .iter()
                    .zip(&stroke.points)
                    .all(|(a, b)| *a == [b.x, b.y]) =>
            {
                p
            }
            _ => return None,
        };
        let width = size.0 as usize;
        let height = size.1 as usize;
        if stroke.tool != Tool::MagicEraser
            || stroke.rotation != 0.0
            || stroke.opacity != 1.0
            || stroke.visual_clip.is_some()
            || self.draft().is_some()
            || !self.element_effective_visible(index)
            || self.element_effective_locked(index)
            || !(3..=512).contains(&r.width)
            || !(6..=96).contains(&r.height)
            || p.x > r.x
            || p.y > r.y
            || p.right() < r.right()
            || p.bottom() < r.bottom()
            || p.right() > width
            || p.bottom() > height
            || width.checked_mul(height)?.checked_mul(4)? != source.len()
            || p.width.checked_mul(p.height)?.checked_mul(4)? != patch.pixels.len()
        {
            return None;
        }
        estimate(source, width, r, patch)
    }
}

fn estimate(
    source: &[u8],
    width: usize,
    rect: PixelRect,
    patch: &InpaintPatch,
) -> Option<RefillHint> {
    // Compare against the repaired paper, not a single global color. Grid lines
    // that survived the repair and the unmasked halo contribute no ink.
    let p = patch.rect;
    let pixels = || {
        (rect.y..rect.bottom()).flat_map(|y| {
            let src = (y * width + rect.x) * 4;
            let dst = ((y - p.y) * p.width + rect.x - p.x) * 4;
            source[src..src + rect.width * 4]
                .chunks_exact(4)
                .zip(patch.pixels[dst..dst + rect.width * 4].chunks_exact(4))
                .enumerate()
                // Exclude protected neighbors, brush gaps and sampling padding.
                .filter(|(_, (_, b))| b[3] != 0)
                .map(move |(x, (a, b))| (x, y, a, b))
        })
    };
    let delta = |a: &[u8], b: &[u8]| {
        a[0].abs_diff(b[0])
            .max(a[1].abs_diff(b[1]))
            .max(a[2].abs_diff(b[2]))
    };
    let mut histogram = [0usize; 256];
    for (_, _, a, b) in pixels() {
        if a[3] != 255 || b[3] != 255 {
            return None;
        }
        histogram[delta(a, b) as usize] += 1;
    }
    // A handful of JPEG outliers must not determine the text color. Prefer
    // the strongest 5% of the strokes over antialiased edge pixels.
    let count: usize = histogram[40..].iter().sum();
    if count < 8 {
        return None;
    }
    let mut strong = 0;
    let cutoff = (40..=255).rev().find(|&d| {
        strong += histogram[d];
        strong >= (count / 20).max(3)
    })? as u8;
    let mut ink = [[0usize; 256]; 3];
    let mut columns = [false; 512];
    let (mut left, mut right, mut top, mut bottom) = (rect.width, 0, rect.bottom(), 0);
    let mut area = 0;
    let mut separated = false;
    let mut paper = None;
    for (x, y, a, b) in pixels() {
        let d = delta(a, b);
        if d < (cutoff / 4).max(32) {
            continue;
        }
        separated |= bottom != 0 && y >= bottom + 3;
        paper.get_or_insert([b[0], b[1], b[2]]);
        if d >= cutoff {
            for c in 0..3 {
                ink[c][a[c] as usize] += 1;
            }
        }
        columns[x] = true;
        left = left.min(x);
        right = right.max(x + 1);
        top = top.min(y);
        bottom = y + 1;
        area += 1;
    }
    let h = bottom.checked_sub(top)?;
    let w = right.checked_sub(left)?;
    if h > 72 || w < 3 || area * 24 < w * h {
        return None;
    }
    let [b, g, r] = ink.map(|bins| {
        let mut sum = 0;
        bins.iter()
            .position(|n| {
                sum += n;
                sum > strong / 2
            })
            .unwrap() as u8
    });
    let color = Color(r, g, b);
    if let Some(hint) = grid::fit(source, width, rect.x + left, top..bottom, paper?, color) {
        return Some(hint);
    }
    if separated || h < 6 || area * 5 > w * h * 4 {
        return None;
    }
    // Square glyphs usually extend below the alphabetic baseline, unlike
    // digits. Estimate in image pixels; the host applies actual font metrics.
    let mut runs: Vec<_> = columns[left..right]
        .split(|v| !v)
        .map(|v| v.len())
        .filter(|&n| n > 0)
        .collect();
    let mid = runs.len() / 2;
    let square = *runs.select_nth_unstable(mid).1 * 5 >= h * 4;
    let font_size = (h as f32 / if square { 0.94 } else { 0.77 }).round();
    Some(RefillHint {
        color,
        grid_bold: None,
        font_size,
        baseline: Point {
            x: (rect.x + left) as f32 - (font_size * 0.05).round(),
            y: bottom as f32
                - if square {
                    (font_size * 0.1).round()
                } else {
                    0.0
                },
        },
    })
}
