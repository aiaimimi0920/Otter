//! Edge-scanline dominant background color sampler for StripInsert gap fusion.
//! Uses RGB555 mode bucketing with in-bucket premultiplied BGRA averaging to reject text strokes.
use crate::raster_strip::Axis;
use crate::{
    crop_geometry::Rect,
    image_projection::{Projection, Sampling},
    viewport::checked_image_bytes,
};
use std::collections::HashMap;

const TRANSPARENT_ALPHA_THRESHOLD: u8 = 32;

const fn full_rect((w, h): (u32, u32)) -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        width: w as f64,
        height: h as f64,
    }
}

/// One visible logical frame, shared by commit and preview. Fractional origins are never rounded.
#[derive(Clone, Copy, Debug)]
pub struct StripView {
    pub frame: Rect,
    pub size: (u32, u32),
    pub base: Projection,
    sampling: Sampling,
}

impl StripView {
    pub fn new(frame: Rect, size: (u32, u32), mapping: Option<Projection>) -> Option<Self> {
        let full = full_rect(size);
        let mapping = mapping.unwrap_or(Projection {
            source: full,
            target: full,
        });
        let base = Projection {
            source: Rect {
                x: mapping.source.x
                    + (frame.x - mapping.target.x) * mapping.source.width / mapping.target.width,
                y: mapping.source.y
                    + (frame.y - mapping.target.y) * mapping.source.height / mapping.target.height,
                width: frame.width * mapping.source.width / mapping.target.width,
                height: frame.height * mapping.source.height / mapping.target.height,
            },
            target: Rect {
                x: 0.0,
                y: 0.0,
                ..frame
            },
        };
        let visible = (frame.width.ceil() as u32, frame.height.ceil() as u32);
        if visible.0 > super::raster_strip::MAX_STRIP_EDGE
            || visible.1 > super::raster_strip::MAX_STRIP_EDGE
        {
            return None;
        }
        checked_image_bytes(visible.0, visible.1)?;
        let sampling = Projection::clipped(base.source, base.target, size)?;
        Some(Self {
            frame,
            size: visible,
            base,
            sampling,
        })
    }

    pub fn base_pixel(self, pixels: &[u8], size: (u32, u32), x: u32, y: u32) -> [u8; 4] {
        if x < self.size.0 && y < self.size.1 {
            if let Some((ox, oy)) = self.direct_offset(size) {
                let off = ((oy + y) as usize * size.0 as usize + (ox + x) as usize) * 4;
                if let Some(s) = pixels.get(off..off + 4) {
                    return [s[0], s[1], s[2], s[3]];
                }
            }
        }
        sample_projected(pixels, size, self.sampling, x, y)
    }

    pub fn direct_offset(self, size: (u32, u32)) -> Option<(u32, u32)> {
        let Sampling::Region(p) = self.sampling else {
            return None;
        };
        let exact = p.target == full_rect(self.size)
            && (p.source.width, p.source.height) == (p.target.width, p.target.height)
            && p.source.x >= 0.0
            && p.source.y >= 0.0
            && p.source.x.fract() == 0.0
            && p.source.y.fract() == 0.0;
        if !exact {
            return None;
        }
        let (ox, oy) = (p.source.x as u32, p.source.y as u32);
        (ox.checked_add(self.size.0)? <= size.0 && oy.checked_add(self.size.1)? <= size.1)
            .then_some((ox, oy))
    }

    pub(super) fn sampling(self) -> Sampling {
        self.sampling
    }

    pub fn annotation_mapping(self, size: (u32, u32)) -> Projection {
        Projection {
            source: full_rect(size),
            target: Rect {
                x: 0.0,
                y: 0.0,
                ..self.frame
            },
        }
    }
}

/// Same pixel-center bilinear sampling and fractional edge coverage as raster_projection, without an image allocation.
pub(super) fn sample_projected(
    pixels: &[u8],
    size: (u32, u32),
    sampling: Sampling,
    x: u32,
    y: u32,
) -> [u8; 4] {
    let Sampling::Region(p) = sampling else {
        return [0; 4];
    };
    let axis = |v: u32, start: f64, len: f64, src: f64, span: f64, limit: u32| {
        let lo = (v as f64).max(start);
        let hi = (v as f64 + 1.0).min(start + len);
        let c = (src + ((lo + hi) * 0.5 - start) * span / len - 0.5).clamp(0.0, limit as f64 - 1.0);
        (c.floor() as u32, c.fract(), (hi - lo).max(0.0))
    };
    let (sx, fx, wx) = axis(
        x,
        p.target.x,
        p.target.width,
        p.source.x,
        p.source.width,
        size.0,
    );
    let (sy, fy, wy) = axis(
        y,
        p.target.y,
        p.target.height,
        p.source.y,
        p.source.height,
        size.1,
    );
    let read = |x: u32, y: u32, ch: usize| {
        pixels
            .get((y as usize * size.0 as usize + x as usize) * 4 + ch)
            .copied()
            .unwrap_or(0) as f64
    };
    std::array::from_fn(|ch| {
        let a = read(sx, sy, ch) * (1.0 - fx) + read((sx + 1).min(size.0 - 1), sy, ch) * fx;
        let b = read(sx, (sy + 1).min(size.1 - 1), ch) * (1.0 - fx)
            + read((sx + 1).min(size.0 - 1), (sy + 1).min(size.1 - 1), ch) * fx;
        ((a * (1.0 - fy) + b * fy) * wx * wy)
            .round()
            .clamp(0.0, 255.0) as u8
    })
}

/// Sample the dominant premultiplied BGRA background color along the scanline(s) adjacent to `split`.
/// Returns `[0, 0, 0, 0]` when more than half of the sampled pixels are transparent (`alpha < 32`).
pub fn sample_edge_color(pixels: &[u8], size: (u32, u32), axis: Axis, split: u32) -> [u8; 4] {
    if checked_image_bytes(size.0, size.1) != Some(pixels.len()) {
        return [0, 0, 0, 0];
    }
    StripView::new(full_rect(size), size, None).map_or([0; 4], |view| {
        sample_edge_color_in_view(pixels, size, view, axis, split)
    })
}

pub fn sample_edge_color_in_view(
    pixels: &[u8],
    size: (u32, u32),
    view: StripView,
    axis: Axis,
    split: u32,
) -> [u8; 4] {
    let (len, span) = if axis == Axis::Horizontal {
        (view.size.1, view.size.0)
    } else {
        (view.size.0, view.size.1)
    };
    sample_lines(axis, len, span, split, |x, y| {
        view.base_pixel(pixels, size, x, y)
    })
}

fn sample_lines(
    axis: Axis,
    len: u32,
    span: u32,
    split: u32,
    pixel: impl Fn(u32, u32) -> [u8; 4],
) -> [u8; 4] {
    let clamped = split.min(len);
    let lines = [clamped.saturating_sub(1), clamped.min(len - 1)];
    let line_count = if clamped == 0 || clamped == len { 1 } else { 2 };
    let mut total = 0usize;
    let mut transparent = 0usize;
    // Key: RGB555 bucket; Value: (count, sum_b, sum_g, sum_r, sum_a) of raw premultiplied bytes.
    let mut buckets: HashMap<u16, (u32, u64, u64, u64, u64)> = HashMap::new();
    for &line in &lines[..line_count] {
        for along in 0..span {
            let (x, y) = if axis == Axis::Horizontal {
                (along, line)
            } else {
                (line, along)
            };
            accumulate(&pixel(x, y), &mut total, &mut transparent, &mut buckets);
        }
    }

    if total == 0 || transparent * 2 > total {
        return [0, 0, 0, 0];
    }
    let Some((_, (count, sb, sg, sr, sa))) = buckets
        .into_iter()
        .max_by(|(k1, v1), (k2, v2)| v1.0.cmp(&v2.0).then_with(|| k2.cmp(k1)))
    else {
        return [0, 0, 0, 0];
    };
    let count = u64::from(count.max(1));
    let half = count / 2;
    let a = ((sa + half) / count).min(255) as u8;
    let b = ((sb + half) / count).min(u64::from(a)) as u8;
    let g = ((sg + half) / count).min(u64::from(a)) as u8;
    let r = ((sr + half) / count).min(u64::from(a)) as u8;
    [b, g, r, a]
}

#[inline]
fn accumulate(
    px: &[u8],
    total: &mut usize,
    transparent: &mut usize,
    buckets: &mut HashMap<u16, (u32, u64, u64, u64, u64)>,
) {
    *total += 1;
    let (b, g, r, a) = (px[0], px[1], px[2], px[3]);
    if a < TRANSPARENT_ALPHA_THRESHOLD {
        *transparent += 1;
        return;
    }
    let key = rgb555_key(b, g, r, a);
    let entry = buckets.entry(key).or_insert((0, 0, 0, 0, 0));
    entry.0 += 1;
    entry.1 += u64::from(b);
    entry.2 += u64::from(g);
    entry.3 += u64::from(r);
    entry.4 += u64::from(a);
}

#[inline]
fn rgb555_key(b: u8, g: u8, r: u8, a: u8) -> u16 {
    let (ur, ug, ub) = if a == 255 {
        (u16::from(r), u16::from(g), u16::from(b))
    } else {
        let a32 = u32::from(a);
        let half = a32 / 2;
        (
            ((u32::from(r) * 255 + half) / a32).min(255) as u16,
            ((u32::from(g) * 255 + half) / a32).min(255) as u16,
            ((u32::from(b) * 255 + half) / a32).min(255) as u16,
        )
    };
    ((ur >> 3) << 10) | ((ug >> 3) << 5) | (ub >> 3)
}
