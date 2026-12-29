//! Dual-path offline background-inpainting engine for Magic Eraser and inline OCR edits.
//! Path A interpolates flat/linear-gradient UI backgrounds; Path B runs bounded Telea FMM.
use crate::{
    pixels::{self, Pixels},
    translation_block_layout::PixelRect,
    translation_color_fit::Field,
};

#[path = "magic_inpaint_bands.rs"]
mod bands;
#[path = "magic_inpaint_brush.rs"]
mod brush;
#[path = "magic_inpaint_edges.rs"]
mod edges;
#[path = "magic_inpaint_fmm.rs"]
pub mod fmm;
#[path = "magic_inpaint_neighbor.rs"]
mod neighbor;
#[path = "magic_inpaint_texture.rs"]
mod texture;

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
    cancelled: &dyn Fn() -> bool,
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
            // Restrict distance tests to each capsule, not the entire stroke for each pixel.
            for (i, &[ax, ay]) in points.iter().enumerate() {
                if cancelled() {
                    return Err(InpaintError::Cancelled);
                }
                let [bx, by] = points[i.saturating_sub(1)];
                let vx = bx - ax;
                let vy = by - ay;
                let len2 = vx * vx + vy * vy;
                let x0 = ((ax.min(bx) - radius).floor() as usize).max(rect.x);
                let x1 = ((ax.max(bx) + radius).ceil() as usize).min(rect.right());
                let y0 = ((ay.min(by) - radius).floor() as usize).max(rect.y);
                let y1 = ((ay.max(by) + radius).ceil() as usize).min(rect.bottom());
                for y in y0..y1 {
                    let py = y as f32 + 0.5 - ay;
                    for x in x0..x1 {
                        let idx = (y - rect.y) * rect.width + x - rect.x;
                        if mask[idx] != 0 {
                            continue;
                        }
                        let px = x as f32 + 0.5 - ax;
                        let t = if len2 <= 1.0e-6 {
                            0.
                        } else {
                            ((px * vx + py * vy) / len2).clamp(0., 1.)
                        };
                        let (dx, dy) = (px - vx * t, py - vy * t);
                        if dx * dx + dy * dy <= r2 {
                            mask[idx] = 1;
                        }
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
    let (rect, mut mask) = rasterize_mask(shape, usize_size, &cancelled)?;
    let bounds = neighbor::protect(source, img_w, rect, &mut mask, &cancelled)?;
    let target = match shape {
        MaskShape::Rect(target) => Some(PixelRect {
            x: bounds.start.max(target.x),
            width: bounds.end.min(target.right()) - bounds.start.max(target.x),
            ..*target
        }),
        MaskShape::Brush { .. } => None,
    };
    let bands = target.and_then(|t| bands::Plan::detect(source, img_w, rect, t, engine));
    if let (InpaintEngine::Auto, Some(plan)) = (engine, &bands) {
        if let Some(patch) = plan.direct(&cancelled)? {
            return Ok(patch);
        }
    }
    let paper = if target.is_none() {
        brush::Paper::detect(source, usize_size, rect, &mask)
    } else {
        None
    };
    if let (InpaintEngine::Auto, Some(paper)) = (engine, &paper) {
        return paper.fill(rect, &mask, &cancelled);
    }
    let mut patch = inpaint_with_mask(source, usize_size, rect, &mask, engine, &cancelled)?;
    // The surrounding field is sampled for repair, not part of the annotation. A new
    // brush stroke must never paint the original image over a previous repair.
    let out = patch.pixels.as_mut_unique().expect("new inpaint patch");
    if let (InpaintEngine::Auto, Some(target)) = (engine, target) {
        texture::restore(source, usize_size, out, rect, target, &cancelled)?;
    }
    if let Some(plan) = bands {
        plan.paint_opaque(out);
    } else if let Some(paper) = paper {
        paper.paint(out, rect, &mask, &cancelled)?;
    } else if matches!(shape, MaskShape::Brush { .. }) {
        continue_brush_bands(source, img_w, rect, &mask, out);
    }
    for (p, &m) in out.chunks_exact_mut(4).zip(&mask) {
        if m == 0 {
            p.fill(0);
        }
    }
    Ok(patch)
}

// Flat panels and ruled backgrounds can be recovered exactly. Require agreement on
// both sides of every run along an axis; one accidental match must not stripe photos.
fn continue_brush_bands(
    source: &[u8],
    stride: usize,
    rect: PixelRect,
    mask: &[u8],
    out: &mut [u8],
) {
    let pixel = |i: usize| {
        let j = ((rect.y + i / rect.width) * stride + rect.x + i % rect.width) * 4;
        &source[j..j + 4]
    };
    for (lines, len, step, pitch) in [
        (rect.height, rect.width, 1, rect.width),
        (rect.width, rect.height, rect.width, 1),
    ] {
        let mut pass = |write: bool| {
            for line in 0..lines {
                let idx = |k| line * pitch + k * step;
                let mut k = 0;
                while k < len {
                    if mask[idx(k)] == 0 {
                        k += 1;
                        continue;
                    }
                    let start = k;
                    while k < len && mask[idx(k)] != 0 {
                        k += 1;
                    }
                    if start < 2 || k + 1 >= len {
                        return false;
                    }
                    let sample = pixel(idx(start - 1));
                    if sample[3] != 255
                        || [start - 2, k, k + 1].into_iter().any(|j| {
                            let p = pixel(idx(j));
                            mask[idx(j)] != 0
                                || p[3] != 255
                                || (0..3).any(|c| p[c].abs_diff(sample[c]) > 1)
                        })
                    {
                        return false;
                    }
                    if write {
                        for j in start..k {
                            let i = idx(j) * 4;
                            if out[i + 3] == 255 {
                                out[i..i + 4].copy_from_slice(sample);
                            }
                        }
                    }
                }
            }
            true
        };
        if pass(false) {
            pass(true);
            break;
        }
    }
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
    if mask.len() != area || !mask.contains(&0) {
        return Err(InpaintError::Geometry);
    }
    if cancelled() {
        return Err(InpaintError::Cancelled);
    }
    let out_lease = pixels::reserve(area * 4).ok_or(InpaintError::Budget)?;
    let _scratch =
        pixels::reserve(area + (rect.width + rect.height) * 6).ok_or(InpaintError::Budget)?;
    let mut patch = vec![0u8; area * 4];
    for y in 0..rect.height {
        let src_off = ((rect.y + y) * img_w + rect.x) * 4;
        let dst_off = y * rect.width * 4;
        patch[dst_off..dst_off + rect.width * 4]
            .copy_from_slice(&source[src_off..src_off + rect.width * 4]);
    }
    // OCR already selected the photographic solver. Only auto selection and
    // gradient reconstruction need to sample the exterior ring here.
    let field = (engine != InpaintEngine::TeleaFmm)
        .then(|| Field::sample(source, size, rect))
        .filter(|f| engine == InpaintEngine::UiGradient || !f.photographic);
    let Some(field) = field else {
        match run_fmm_tiled(&mut patch, rect.width, rect.height, mask, cancelled) {
            Ok(()) => {
                return Ok(InpaintPatch {
                    rect,
                    pixels: Pixels::from_reserved(patch, out_lease),
                    used_fmm: true,
                });
            }
            Err(true) => return Err(InpaintError::Cancelled),
            Err(false) => {
                return Err(InpaintError::Budget);
            }
        }
    };
    for (y, row) in patch.chunks_exact_mut(rect.width * 4).enumerate() {
        if y % 64 == 0 && cancelled() {
            return Err(InpaintError::Cancelled);
        }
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
    Ok(InpaintPatch {
        rect,
        pixels: Pixels::from_reserved(patch, out_lease),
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
    // Start from a real seed. Each subsequent tile shares a solved strip
    // with its predecessor, including tiles wholly inside a large mask.
    let seed = mask.iter().position(|&v| v == 0).ok_or(false)?;
    let starts = |len: usize, pos: usize| {
        let last = len.saturating_sub(fmm::FMM_TILE_LIMIT).div_ceil(step);
        let first = (pos / step).min(last);
        (first..=last)
            .chain((0..first).rev())
            .map(move |i| i * step)
    };
    let _mask_lease = pixels::reserve(mask.len()).ok_or(false)?;
    let mut pending = mask.to_vec();
    for y0 in starts(h, seed / w) {
        let th = (h - y0).min(fmm::FMM_TILE_LIMIT);
        for x0 in starts(w, seed % w) {
            if cancelled() {
                return Err(true);
            }
            let tw = (w - x0).min(fmm::FMM_TILE_LIMIT);
            let _tile_lease = pixels::reserve(tw * th * 5).ok_or(false)?;
            let mut tile = vec![0u8; tw * th * 4];
            let mut tmask = vec![0u8; tw * th];
            let mut any = false;
            for ty in 0..th {
                let src = ((y0 + ty) * w + x0) * 4;
                let dst = ty * tw * 4;
                tile[dst..dst + tw * 4].copy_from_slice(&buf[src..src + tw * 4]);
                let msrc = (y0 + ty) * w + x0;
                let mdst = ty * tw;
                tmask[mdst..mdst + tw].copy_from_slice(&pending[msrc..msrc + tw]);
                any |= tmask[mdst..mdst + tw].iter().any(|&v| v != 0);
            }
            if any {
                // A fully masked tile has no seed: returning its input would revive erased ink.
                if !tmask.contains(&0) {
                    return Err(false);
                }
                fmm::run_tile(&mut tile, tw, th, &tmask, cancelled)?;
                for ty in 0..th {
                    let dst = ((y0 + ty) * w + x0) * 4;
                    let src = ty * tw * 4;
                    let msrc = ty * tw;
                    for tx in 0..tw {
                        if tmask[msrc + tx] != 0 {
                            pending[dst / 4 + tx] = 0;
                            buf[dst + tx * 4..dst + tx * 4 + 4]
                                .copy_from_slice(&tile[src + tx * 4..src + tx * 4 + 4]);
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// Replace only nontransparent patch pixels, preserving adjacent edits.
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
#[path = "magic_inpaint_neighbor_tests.rs"]
mod neighbor_tests;
#[cfg(test)]
#[path = "magic_inpaint_tests.rs"]
mod tests;
