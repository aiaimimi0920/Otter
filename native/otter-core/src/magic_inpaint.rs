//! Dual-path offline background-inpainting engine for Magic Eraser and inline OCR edits.
//! Path A interpolates flat/linear-gradient UI backgrounds; Path B runs bounded Telea FMM.
use crate::{
    pixels::{self, Pixels},
    translation_block_layout::PixelRect,
    translation_color_fit::{self as color, Field},
};

#[path = "magic_inpaint_fmm.rs"]
pub mod fmm;

const PADDING: usize = 3;
const MAX_PATCH_AREA: usize = 1024 * 1024;
const TILE_OVERLAP: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InpaintEngine {
    #[default]
    Auto,
    UiGradient,
    TeleaFmm,
}

impl InpaintEngine {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::UiGradient => "ui",
            Self::TeleaFmm => "fmm",
        }
    }

    pub fn from_str_name(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "ui" => Some(Self::UiGradient),
            "fmm" => Some(Self::TeleaFmm),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::UiGradient,
            Self::UiGradient => Self::TeleaFmm,
            Self::TeleaFmm => Self::Auto,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MaskShape {
    Rect(PixelRect),
    Brush { points: Vec<[f32; 2]>, radius: f32 },
}

#[derive(Clone, Debug)]
pub struct InpaintPatch {
    pub rect: PixelRect,
    pub pixels: Pixels,
    pub used_fmm: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InpaintError {
    Geometry,
    Budget,
    Cancelled,
}

/// Compute tight padded bounding rectangle and rasterized binary mask (`1 = inpaint, 0 = keep`).
fn rasterize_mask(
    shape: &MaskShape,
    size: (usize, usize),
) -> Result<(PixelRect, Vec<u8>), InpaintError> {
    match shape {
        MaskShape::Rect(raw) => {
            if raw.width == 0 || raw.height == 0 || raw.right() > size.0 || raw.bottom() > size.1 {
                return Err(InpaintError::Geometry);
            }
            let rect = raw.padded(PADDING, size);
            let area = rect
                .width
                .checked_mul(rect.height)
                .filter(|&n| n <= MAX_PATCH_AREA)
                .ok_or(InpaintError::Budget)?;
            let mut mask = vec![0u8; area];
            for y in raw.y..raw.bottom() {
                let row_off = (y - rect.y) * rect.width;
                let x0 = raw.x - rect.x;
                mask[row_off + x0..row_off + x0 + raw.width].fill(1);
            }
            Ok((rect, mask))
        }
        MaskShape::Brush { points, radius } => {
            if points.is_empty() || !radius.is_finite() || *radius <= 0.0 || *radius > 128.0 {
                return Err(InpaintError::Geometry);
            }
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for &[x, y] in points {
                if !x.is_finite() || !y.is_finite() {
                    return Err(InpaintError::Geometry);
                }
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
            let raw = PixelRect::clipped(
                [
                    f64::from(min_x - radius),
                    f64::from(min_y - radius),
                    f64::from((max_x - min_x) + radius * 2.0),
                    f64::from((max_y - min_y) + radius * 2.0),
                ],
                (size.0 as u32, size.1 as u32),
            )
            .ok_or(InpaintError::Geometry)?;
            let rect = raw.padded(PADDING, size);
            let area = rect
                .width
                .checked_mul(rect.height)
                .filter(|&n| n <= MAX_PATCH_AREA)
                .ok_or(InpaintError::Budget)?;
            let mut mask = vec![0u8; area];
            let r2 = radius * radius;
            for y in 0..rect.height {
                let py = (rect.y + y) as f32 + 0.5;
                for x in 0..rect.width {
                    let px = (rect.x + x) as f32 + 0.5;
                    if dist_to_polyline_sq(px, py, points) <= r2 {
                        mask[y * rect.width + x] = 1;
                    }
                }
            }
            if !mask.iter().any(|&v| v != 0) {
                return Err(InpaintError::Geometry);
            }
            Ok((rect, mask))
        }
    }
}

#[inline]
fn dist_to_polyline_sq(px: f32, py: f32, points: &[[f32; 2]]) -> f32 {
    if points.len() == 1 {
        let [ax, ay] = points[0];
        let dx = px - ax;
        let dy = py - ay;
        return dx * dx + dy * dy;
    }
    let mut best = f32::INFINITY;
    for pair in points.windows(2) {
        let [ax, ay] = pair[0];
        let [bx, by] = pair[1];
        let vx = bx - ax;
        let vy = by - ay;
        let len2 = vx * vx + vy * vy;
        let t = if len2 <= 1.0e-6 {
            0.0
        } else {
            (((px - ax) * vx + (py - ay) * vy) / len2).clamp(0.0, 1.0)
        };
        let dx = px - (ax + vx * t);
        let dy = py - (ay + vy * t);
        best = best.min(dx * dx + dy * dy);
    }
    best
}

/// Dual-path inpaint over a rectangular or freehand capsule mask in a PBGRA image buffer.
pub fn inpaint_region(
    source: &Pixels,
    size: (u32, u32),
    shape: &MaskShape,
    engine: InpaintEngine,
    cancelled: impl Fn() -> bool,
) -> Result<InpaintPatch, InpaintError> {
    let usize_size = (size.0 as usize, size.1 as usize);
    let (img_w, img_h) = usize_size;
    if img_w.checked_mul(img_h).and_then(|n| n.checked_mul(4)) != Some(source.len()) {
        return Err(InpaintError::Geometry);
    }
    if cancelled() {
        return Err(InpaintError::Cancelled);
    }
    let (rect, mask) = rasterize_mask(shape, usize_size)?;
    let mut patch = inpaint_with_mask(source, usize_size, rect, &mask, engine, &cancelled)?;
    // The surrounding field is sampled for repair, not part of the annotation. A new
    // brush stroke must never paint the original image over a previous repair.
    let out = patch.pixels.as_mut_unique().expect("new inpaint patch");
    for (i, p) in out.chunks_exact_mut(4).enumerate() {
        if mask[i] != 0 {
            continue;
        }
        let x = i % rect.width;
        let edge = (x > 0 && mask[i - 1] != 0)
            || (x + 1 < rect.width && mask[i + 1] != 0)
            || (i >= rect.width && mask[i - rect.width] != 0)
            || mask.get(i + rect.width) == Some(&1);
        if !edge {
            p.fill(0);
        }
    }
    Ok(patch)
}

/// Lower-level entry point reusing an existing `mask` (`1 = unknown, 0 = known`) aligned to `rect`.
pub fn inpaint_with_mask(
    source: &Pixels,
    size: (usize, usize),
    rect: PixelRect,
    mask: &[u8],
    engine: InpaintEngine,
    cancelled: &dyn Fn() -> bool,
) -> Result<InpaintPatch, InpaintError> {
    let (img_w, img_h) = size;
    if img_w.checked_mul(img_h).and_then(|n| n.checked_mul(4)) != Some(source.len())
        || rect.width == 0
        || rect.height == 0
        || rect.right() > img_w
        || rect.bottom() > img_h
    {
        return Err(InpaintError::Geometry);
    }
    let area = rect
        .width
        .checked_mul(rect.height)
        .filter(|&n| n <= MAX_PATCH_AREA)
        .ok_or(InpaintError::Budget)?;
    if mask.len() != area {
        return Err(InpaintError::Geometry);
    }
    if cancelled() {
        return Err(InpaintError::Cancelled);
    }
    let out_lease = pixels::reserve(area * 4).ok_or(InpaintError::Budget)?;
    let _scratch = pixels::reserve(area * 4).ok_or(InpaintError::Budget)?;
    let mut patch = vec![0u8; area * 4];
    for y in 0..rect.height {
        let src_off = ((rect.y + y) * img_w + rect.x) * 4;
        let dst_off = y * rect.width * 4;
        patch[dst_off..dst_off + rect.width * 4]
            .copy_from_slice(&source[src_off..src_off + rect.width * 4]);
    }
    let field = Field::sample(source, size, rect);
    let use_fmm = match engine {
        InpaintEngine::Auto => field.photographic,
        InpaintEngine::UiGradient => false,
        InpaintEngine::TeleaFmm => true,
    };
    if use_fmm {
        let mut work = patch.clone();
        match run_fmm_tiled(&mut work, rect.width, rect.height, mask, cancelled) {
            Ok(()) => {
                feather_edges(&patch, &mut work, rect.width, rect.height, mask);
                return Ok(InpaintPatch {
                    rect,
                    pixels: Pixels::from_reserved(work, out_lease),
                    used_fmm: true,
                });
            }
            Err(true) => return Err(InpaintError::Cancelled),
            Err(false) => {
                return Err(InpaintError::Budget);
            }
        }
    }
    let mut work = patch.clone();
    for (y, row) in work.chunks_exact_mut(rect.width * 4).enumerate() {
        let mask_row = &mask[y * rect.width..(y + 1) * rect.width];
        for ((dst, &m), bg) in row
            .chunks_exact_mut(4)
            .zip(mask_row)
            .zip(field.row(rect, y))
        {
            if m != 0 {
                let a = dst[3];
                let rgb = if a == 255 {
                    bg
                } else {
                    bg.map(|v| ((u16::from(v) * u16::from(a) + 127) / 255) as u8)
                };
                dst.copy_from_slice(&[rgb[2], rgb[1], rgb[0], a]);
            }
        }
    }
    feather_edges(&patch, &mut work, rect.width, rect.height, mask);
    Ok(InpaintPatch {
        rect,
        pixels: Pixels::from_reserved(work, out_lease),
        used_fmm: false,
    })
}

fn run_fmm_tiled(
    buf: &mut [u8],
    w: usize,
    h: usize,
    mask: &[u8],
    cancelled: &dyn Fn() -> bool,
) -> Result<(), bool> {
    if w <= fmm::FMM_TILE_LIMIT && h <= fmm::FMM_TILE_LIMIT {
        return fmm::run_tile(buf, w, h, mask, cancelled);
    }
    let step = fmm::FMM_TILE_LIMIT - TILE_OVERLAP * 2;
    let mut y0 = 0;
    while y0 < h {
        let th = (h - y0).min(fmm::FMM_TILE_LIMIT);
        let mut x0 = 0;
        while x0 < w {
            let tw = (w - x0).min(fmm::FMM_TILE_LIMIT);
            let mut tile = vec![0u8; tw * th * 4];
            let mut tmask = vec![0u8; tw * th];
            let mut any = false;
            for ty in 0..th {
                let src = ((y0 + ty) * w + x0) * 4;
                let dst = ty * tw * 4;
                tile[dst..dst + tw * 4].copy_from_slice(&buf[src..src + tw * 4]);
                let msrc = (y0 + ty) * w + x0;
                let mdst = ty * tw;
                tmask[mdst..mdst + tw].copy_from_slice(&mask[msrc..msrc + tw]);
                any |= tmask[mdst..mdst + tw].iter().any(|&v| v != 0);
            }
            if any {
                fmm::run_tile(&mut tile, tw, th, &tmask, cancelled)?;
                for ty in 0..th {
                    let dst = ((y0 + ty) * w + x0) * 4;
                    let src = ty * tw * 4;
                    let msrc = ty * tw;
                    for tx in 0..tw {
                        if tmask[msrc + tx] != 0 {
                            buf[dst + tx * 4..dst + tx * 4 + 4]
                                .copy_from_slice(&tile[src + tx * 4..src + tx * 4 + 4]);
                        }
                    }
                }
            }
            if x0 + tw >= w {
                break;
            }
            x0 += step;
        }
        if y0 + th >= h {
            break;
        }
        y0 += step;
    }
    Ok(())
}

/// Apply 1 px anti-aliased transition feathering just *outside* `mask` toward the nearest
/// inpainted interior pixel, so erased foreground blotches never bleed back inside the mask.
fn feather_edges(_orig: &[u8], out: &mut [u8], w: usize, h: usize, mask: &[u8]) {
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if mask[idx] != 0 {
                continue;
            }
            let neighbor = [
                (x > 0).then(|| idx - 1),
                (x + 1 < w).then(|| idx + 1),
                (y > 0).then(|| idx - w),
                (y + 1 < h).then(|| idx + w),
            ]
            .into_iter()
            .flatten()
            .find(|&n| mask[n] != 0);
            if let Some(nidx) = neighbor {
                // Only unmasked pixels are written; masked neighbors stay immutable.
                let o = &out[idx * 4..idx * 4 + 4];
                let n = &out[nidx * 4..nidx * 4 + 4];
                let blended = color::mix([o[2], o[1], o[0]], [n[2], n[1], n[0]], 64);
                let p = &mut out[idx * 4..idx * 4 + 4];
                p[0] = blended[2];
                p[1] = blended[1];
                p[2] = blended[0];
            }
        }
    }
}

/// Convenience helper returning `(pixels, used_fmm)` for a single pixel rect if callers already have a lease.
pub fn composite_patch(base: &mut [u8], width: usize, patch: &InpaintPatch) {
    let stride = patch.rect.width * 4;
    for (row, src) in patch.pixels.chunks_exact(stride).enumerate() {
        let offset = ((patch.rect.y + row) * width + patch.rect.x) * 4;
        if offset + stride <= base.len() {
            for (dst, px) in base[offset..offset + stride]
                .chunks_exact_mut(4)
                .zip(src.chunks_exact(4))
            {
                if px[3] != 0 {
                    dst.copy_from_slice(px);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "magic_inpaint_tests.rs"]
mod tests;
