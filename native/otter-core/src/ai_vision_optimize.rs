//! AI Coding visual token optimization: uniform solid-margin auto-trim, budgeted downscale-only
//! area resampling with mild text sharpening, and deterministic `0..=1000` coordinate remapping.
use crate::{
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
    wave3_prefs::AiVisionPrefs,
};
use std::sync::atomic::{AtomicBool, Ordering};

const MIN_TRIM_SOURCE_EDGE: u32 = 96;
const MIN_CONTENT_EDGE: u32 = 16;
const SAFETY_MARGIN_PX: u32 = 8;
const COLOR_TOLERANCE: u8 = 2;
const SHARPEN_AMOUNT: f32 = 0.28;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrimRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transform {
    pub physical_size: [u32; 2],
    pub trim: TrimRect,
    pub output_size: [u32; 2],
    pub solid_margin_trimmed: bool,
}

impl Transform {
    pub fn identity(width: u32, height: u32) -> Self {
        Self {
            physical_size: [width, height],
            trim: TrimRect {
                x: 0,
                y: 0,
                width,
                height,
            },
            output_size: [width, height],
            solid_margin_trimmed: false,
        }
    }

    /// Map a physical-pixel coordinate through `trim` and downscale into output PNG pixels.
    pub fn map_point(&self, p: [f32; 2]) -> [f32; 2] {
        let sx = self.output_size[0] as f32 / self.trim.width.max(1) as f32;
        let sy = self.output_size[1] as f32 / self.trim.height.max(1) as f32;
        [
            ((p[0] - self.trim.x as f32) * sx).clamp(0.0, self.output_size[0] as f32),
            ((p[1] - self.trim.y as f32) * sy).clamp(0.0, self.output_size[1] as f32),
        ]
    }

    /// Normalize an output-PNG pixel coordinate into integer `0..=1000` grid coordinates.
    pub fn normalize_1000(&self, out_pt: [f32; 2]) -> [u16; 2] {
        let nx = (out_pt[0] / self.output_size[0].max(1) as f32 * 1000.0)
            .round()
            .clamp(0.0, 1000.0) as u16;
        let ny = (out_pt[1] / self.output_size[1].max(1) as f32 * 1000.0)
            .round()
            .clamp(0.0, 1000.0) as u16;
        [nx, ny]
    }
}

pub struct OptimizedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
    pub transform: Transform,
}

#[inline]
fn within_tolerance(px: &[u8], ref_px: [u8; 4]) -> bool {
    px[0].abs_diff(ref_px[0]) <= COLOR_TOLERANCE
        && px[1].abs_diff(ref_px[1]) <= COLOR_TOLERANCE
        && px[2].abs_diff(ref_px[2]) <= COLOR_TOLERANCE
        && px[3].abs_diff(ref_px[3]) <= COLOR_TOLERANCE
}

/// Detect uniform outer solid borders (per-channel tolerance `<= 2`), keeping an `8 px`
/// breathing margin. Skips small (`< 96 px`) or all-solid images to preserve icons and fixtures.
pub fn detect_solid_margin_trim(width: u32, height: u32, pbgra: &[u8]) -> TrimRect {
    detect_trim(width, height, pbgra, &AtomicBool::new(false))
}

fn detect_trim(width: u32, height: u32, pbgra: &[u8], stop: &AtomicBool) -> TrimRect {
    let full = TrimRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    if width.max(height) < MIN_TRIM_SOURCE_EDGE
        || width <= MIN_CONTENT_EDGE
        || height <= MIN_CONTENT_EDGE
        || checked_image_bytes(width, height) != Some(pbgra.len())
    {
        return full;
    }
    let w = width as usize;
    let h = height as usize;
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * w + x) * 4;
        [pbgra[i], pbgra[i + 1], pbgra[i + 2], pbgra[i + 3]]
    };

    let top_ref = px(0, 0);
    let mut top = 0usize;
    while top < h {
        if stop.load(Ordering::Relaxed) {
            return full;
        }
        let row = &pbgra[top * w * 4..(top + 1) * w * 4];
        if row.chunks_exact(4).all(|p| within_tolerance(p, top_ref)) {
            top += 1;
        } else {
            break;
        }
    }
    if top == h {
        return full;
    }

    let bot_ref = px(0, h - 1);
    let mut bottom = h;
    while bottom > top {
        if stop.load(Ordering::Relaxed) {
            return full;
        }
        let row = &pbgra[(bottom - 1) * w * 4..bottom * w * 4];
        if row.chunks_exact(4).all(|p| within_tolerance(p, bot_ref)) {
            bottom -= 1;
        } else {
            break;
        }
    }

    // Opposing flat bands can consume the whole image. A seam isn't content.
    if top == bottom {
        return full;
    }
    let left_ref = px(0, top);
    let mut left = 0usize;
    while left < w {
        if stop.load(Ordering::Relaxed) {
            return full;
        }
        let all_match = (top..bottom).all(|y| {
            let i = (y * w + left) * 4;
            within_tolerance(&pbgra[i..i + 4], left_ref)
        });
        if all_match {
            left += 1;
        } else {
            break;
        }
    }

    let right_ref = px(w - 1, top);
    let mut right = w;
    while right > left {
        if stop.load(Ordering::Relaxed) {
            return full;
        }
        let all_match = (top..bottom).all(|y| {
            let i = (y * w + (right - 1)) * 4;
            within_tolerance(&pbgra[i..i + 4], right_ref)
        });
        if all_match {
            right -= 1;
        } else {
            break;
        }
    }

    if left == right {
        return full;
    }
    let x0 = (left as u32).saturating_sub(SAFETY_MARGIN_PX);
    let y0 = (top as u32).saturating_sub(SAFETY_MARGIN_PX);
    let x1 = (right as u32).saturating_add(SAFETY_MARGIN_PX).min(width);
    let y1 = (bottom as u32).saturating_add(SAFETY_MARGIN_PX).min(height);
    if x1 <= x0 || y1 <= y0 || x1 - x0 < MIN_CONTENT_EDGE || y1 - y0 < MIN_CONTENT_EDGE {
        return full;
    }
    TrimRect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    }
}

/// Apply configured solid-margin trim and downscale-only area resampling with mild sharpening.
pub fn optimize_pbgra(
    width: u32,
    height: u32,
    pbgra: &[u8],
    prefs: AiVisionPrefs,
) -> Option<OptimizedImage> {
    optimize_cancellable(width, height, pbgra, prefs, &AtomicBool::new(false))
}

pub fn optimize_cancellable(
    width: u32,
    height: u32,
    pbgra: &[u8],
    prefs: AiVisionPrefs,
    stop: &AtomicBool,
) -> Option<OptimizedImage> {
    if width == 0 || height == 0 || checked_image_bytes(width, height) != Some(pbgra.len()) {
        return None;
    }
    let trim = if prefs.trim_solid_margins {
        detect_trim(width, height, pbgra, stop)
    } else {
        TrimRect {
            x: 0,
            y: 0,
            width,
            height,
        }
    };
    let solid_margin_trimmed =
        trim.x != 0 || trim.y != 0 || trim.width != width || trim.height != height;

    let long_edge = trim.width.max(trim.height);
    let (out_w, out_h, downscale) = match prefs.max_long_edge.limit_px() {
        Some(limit) if long_edge > limit => {
            let scale = f64::from(limit) / f64::from(long_edge);
            let nw = (f64::from(trim.width) * scale)
                .round()
                .clamp(1.0, f64::from(limit)) as u32;
            let nh = (f64::from(trim.height) * scale)
                .round()
                .clamp(1.0, f64::from(limit)) as u32;
            (nw, nh, true)
        }
        _ => (trim.width, trim.height, false),
    };

    if stop.load(Ordering::Acquire) {
        return None;
    }
    let out_bytes = checked_image_bytes(out_w, out_h)?;
    let lease = pixels::reserve(out_bytes)?;
    let out = if !downscale {
        let mut buf = vec![0u8; out_bytes];
        let src_stride = width as usize * 4;
        let dst_stride = out_w as usize * 4;
        for row in 0..out_h as usize {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let sy = trim.y as usize + row;
            let src_off = sy * src_stride + trim.x as usize * 4;
            let dst_off = row * dst_stride;
            buf[dst_off..dst_off + dst_stride]
                .copy_from_slice(&pbgra[src_off..src_off + dst_stride]);
        }
        buf
    } else {
        let h_bytes = checked_image_bytes(out_w, trim.height)?;
        let _tmp_lease = pixels::reserve(h_bytes)?;
        let mut mid = vec![0u8; h_bytes];
        area_resample_horizontal(width, pbgra, trim, out_w, &mut mid, stop)?;
        let mut down = vec![0u8; out_bytes];
        area_resample_vertical(out_w, trim.height, &mid, out_h, &mut down, stop)?;
        drop(mid);
        drop(_tmp_lease);
        let _sharp_lease = pixels::reserve(out_bytes)?;
        unsharp_pbgra(out_w, out_h, &down, SHARPEN_AMOUNT, stop)?
    };

    Some(OptimizedImage {
        width: out_w,
        height: out_h,
        pixels: Pixels::from_reserved(out, lease),
        transform: Transform {
            physical_size: [width, height],
            trim,
            output_size: [out_w, out_h],
            solid_margin_trimmed,
        },
    })
}

fn area_resample_horizontal(
    src_w: u32,
    pbgra: &[u8],
    trim: TrimRect,
    dst_w: u32,
    dst: &mut [u8],
    stop: &AtomicBool,
) -> Option<()> {
    let scale = f64::from(trim.width) / f64::from(dst_w);
    let src_stride = src_w as usize * 4;
    let dst_stride = dst_w as usize * 4;
    // Only the first and last samples can have partial coverage. Keep a bounded
    // span per output column rather than materializing every source weight.
    let mut spans = Vec::with_capacity(dst_w as usize);
    for dx in 0..dst_w as usize {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let fx0 = dx as f64 * scale;
        let fx1 = (dx + 1) as f64 * scale;
        let ix0 = fx0.floor() as usize;
        let ix1 = (fx1.ceil() as usize).min(trim.width as usize);
        let inv = 1.0 / (fx1 - fx0);
        let first = ((((ix0 + 1) as f64).min(fx1) - fx0) * inv) as f32;
        let last = ((fx1 - (ix1 - 1) as f64) * inv) as f32;
        spans.push((ix0, ix1, first, inv as f32, last));
    }
    for row in 0..trim.height as usize {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let srow = (trim.y as usize + row) * src_stride + trim.x as usize * 4;
        for (dx, &(start, end, first, full, last)) in spans.iter().enumerate() {
            let mut acc = [0.0f32; 4];
            for sx in start..end {
                let w = if sx == start {
                    first
                } else if sx + 1 == end {
                    last
                } else {
                    full
                };
                let off = srow + sx * 4;
                acc[0] += pbgra[off] as f32 * w;
                acc[1] += pbgra[off + 1] as f32 * w;
                acc[2] += pbgra[off + 2] as f32 * w;
                acc[3] += pbgra[off + 3] as f32 * w;
            }
            let d = row * dst_stride + dx * 4;
            for c in 0..4 {
                dst[d + c] = acc[c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Some(())
}

#[test]
fn horizontal_spans_match_area_weights_for_offset_and_fractional_edges() {
    let source: Vec<u8> = (0..17 * 6 * 4).map(|i| (i * 79) as u8).collect();
    for width in 1..=14 {
        let trim = TrimRect {
            x: 2,
            y: 1,
            width,
            height: 4,
        };
        for out in 1..=width {
            let mut actual = vec![0; out as usize * 16];
            area_resample_horizontal(17, &source, trim, out, &mut actual, &AtomicBool::new(false))
                .unwrap();
            let scale = width as f64 / out as f64;
            for (i, value) in actual.into_iter().enumerate() {
                let x = i / 4 % out as usize;
                let row = i / 4 / out as usize;
                let (a, b) = (x as f64 * scale, (x + 1) as f64 * scale);
                let sum: f32 = (0..width as usize)
                    .map(|j| {
                        let span = (b.min((j + 1) as f64) - a.max(j as f64)).max(0.0);
                        source[((row + 1) * 17 + j + 2) * 4 + i % 4] as f32
                            * (span * (1.0 / (b - a))) as f32
                    })
                    .sum();
                assert_eq!(value, sum.round() as u8, "{width} -> {out}, byte {i}");
            }
        }
    }
}

fn area_resample_vertical(
    w: u32,
    src_h: u32,
    src: &[u8],
    dst_h: u32,
    dst: &mut [u8],
    stop: &AtomicBool,
) -> Option<()> {
    let scale = f64::from(src_h) / f64::from(dst_h);
    let stride = w as usize * 4;
    for dy in 0..dst_h as usize {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let fy0 = dy as f64 * scale;
        let fy1 = (dy + 1) as f64 * scale;
        let iy0 = fy0.floor() as usize;
        let iy1 = (fy1.ceil() as usize).min(src_h as usize);
        let inv = 1.0 / (fy1 - fy0);
        let drow = dy * stride;
        for x in 0..w as usize {
            let mut acc = [0.0f32; 4];
            for iy in iy0..iy1 {
                let weight = ((((iy + 1) as f64).min(fy1) - (iy as f64).max(fy0)) * inv) as f32;
                let off = iy * stride + x * 4;
                acc[0] += src[off] as f32 * weight;
                acc[1] += src[off + 1] as f32 * weight;
                acc[2] += src[off + 2] as f32 * weight;
                acc[3] += src[off + 3] as f32 * weight;
            }
            let d = drow + x * 4;
            for c in 0..4 {
                dst[d + c] = acc[c].round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Some(())
}

/// Mild 3x3 unsharp mask preserving premultiplied alpha invariants (`RGB <= A`).
fn unsharp_pbgra(w: u32, h: u32, src: &[u8], amount: f32, stop: &AtomicBool) -> Option<Vec<u8>> {
    let mut out = src.to_vec();
    if w < 3 || h < 3 || amount <= 0.0 {
        return Some(out);
    }
    let stride = w as usize * 4;
    let amount = amount.min(0.35);
    for y in 1..h as usize - 1 {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        for x in 1..w as usize - 1 {
            let off = y * stride + x * 4;
            let a = src[off + 3];
            let max_rgb = f32::from(a);
            for c in 0..3 {
                let center = src[off + c] as f32;
                let blur = (src[off - stride + c] as f32
                    + src[off + stride + c] as f32
                    + src[off - 4 + c] as f32
                    + src[off + 4 + c] as f32)
                    * 0.25;
                let val = center + (center - blur) * amount;
                out[off + c] = val.round().clamp(0.0, max_rgb) as u8;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "ai_vision_optimize_tests.rs"]
mod tests;
