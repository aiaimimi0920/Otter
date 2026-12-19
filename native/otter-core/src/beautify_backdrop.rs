//! Adaptive frosted backdrop generation for Beautify frames from downsampled source images.
//! Runs purely in CPU memory without Win32 handles; respects cancellation at every stage.
use crate::{
    blur::{self, BlurError, Region},
    pixels::Pixels,
    viewport::checked_image_bytes,
};

const SMALL_LONG: u32 = 96;
const OUTER_LONG: u32 = 128;
const BLUR_SIGMA: f32 = 14.0;
const BLUR_PAD: u32 = 42;
const CHROMA_GAIN: f32 = 1.32;
const EDGE_EXPAND: f32 = 1.35;
const DITHER_AMP: f32 = 0.75;

const BAYER_4X4: [[f32; 4]; 4] = [
    [0.5 / 16.0, 8.5 / 16.0, 2.5 / 16.0, 10.5 / 16.0],
    [12.5 / 16.0, 4.5 / 16.0, 14.5 / 16.0, 6.5 / 16.0],
    [3.5 / 16.0, 11.5 / 16.0, 1.5 / 16.0, 9.5 / 16.0],
    [15.5 / 16.0, 7.5 / 16.0, 13.5 / 16.0, 5.5 / 16.0],
];

/// Pre-blurred low-resolution adaptive backdrop ready for lock-free per-pixel sampling.
#[derive(Clone, Debug)]
pub struct Backdrop {
    width: u32,
    height: u32,
    pixels: Pixels,
}

impl Backdrop {
    #[inline(never)]
    pub fn prepare_atomic(
        source: &Pixels,
        src: (u32, u32),
        out: (u32, u32),
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Self, BlurError> {
        Self::prepare(source, src, out, blur::cancel_check(cancel))
    }

    pub fn prepare(
        source: &Pixels,
        src: (u32, u32),
        out: (u32, u32),
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, BlurError> {
        let valid = src.0 > 0
            && src.1 > 0
            && out.0 > 0
            && out.1 > 0
            && checked_image_bytes(src.0, src.1) == Some(source.len());
        if !valid {
            return Err(BlurError::InvalidInput);
        }
        if cancelled() {
            return Err(BlurError::Cancelled);
        }
        let small_sz = if src.0.max(src.1) <= SMALL_LONG {
            src
        } else {
            scale_grid(src, SMALL_LONG, 16)
        };
        let matte = edge_average_luma(source, src);
        let (mut small, _lease) = downsample_area(source, src, small_sz, matte, &cancelled)?;
        condition_palette(&mut small);
        let outer = scale_grid(out, OUTER_LONG, 24);
        let padded = build_padded_radial(&small, small_sz, outer, &cancelled)?;
        let pad_sz = (outer.0 + BLUR_PAD * 2, outer.1 + BLUR_PAD * 2);
        let area = Region {
            x: BLUR_PAD,
            y: BLUR_PAD,
            width: outer.0,
            height: outer.1,
        };
        let pixels = blur::region_precise_ref(&padded, pad_sz, area, BLUR_SIGMA, &cancelled)?;
        Ok(Self {
            width: outer.0,
            height: outer.1,
            pixels,
        })
    }

    pub fn grid_size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Bilinearly upsample the blurred backdrop with deterministic 4x4 Bayer dithering.
    pub fn sample_rgb(&self, x: u32, y: u32, out: (u32, u32)) -> [u8; 3] {
        let fx = sample_coord(x, out.0, self.width);
        let fy = sample_coord(y, out.1, self.height);
        let dither = (BAYER_4X4[(y & 3) as usize][(x & 3) as usize] - 0.5) * DITHER_AMP;
        let rgb = bilerp_grid((self.width, self.height), fx, fy, |gx, gy| {
            let i = (gy as usize * self.width as usize + gx as usize) * 4;
            [
                self.pixels[i + 2] as f32,
                self.pixels[i + 1] as f32,
                self.pixels[i] as f32,
            ]
        });
        rgb.map(|v| (v + dither).round().clamp(0.0, 255.0) as u8)
    }
}

fn bilerp_grid(
    (w, h): (u32, u32),
    fx: f32,
    fy: f32,
    at: impl Fn(u32, u32) -> [f32; 3],
) -> [f32; 3] {
    let (x0, y0) = (fx.floor() as u32, fy.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let (p00, p10) = (at(x0, y0), at(x1, y0));
    let (p01, p11) = (at(x0, y1), at(x1, y1));
    [0, 1, 2].map(|c| {
        let top = p00[c] + (p10[c] - p00[c]) * tx;
        let bot = p01[c] + (p11[c] - p01[c]) * tx;
        top + (bot - top) * ty
    })
}

fn sample_coord(pos: u32, out_dim: u32, grid_dim: u32) -> f32 {
    if out_dim <= 1 || grid_dim <= 1 {
        return 0.0;
    }
    ((pos as f32 + 0.5) * grid_dim as f32 / out_dim as f32 - 0.5).clamp(0.0, (grid_dim - 1) as f32)
}

fn scale_grid((w, h): (u32, u32), long: u32, min_short: u32) -> (u32, u32) {
    let calc = |s: u32, l: u32| {
        ((u64::from(s) * u64::from(long) + u64::from(l) / 2) / u64::from(l))
            .clamp(u64::from(min_short), u64::from(long)) as u32
    };
    if w >= h {
        (long, calc(h, w))
    } else {
        (calc(w, h), long)
    }
}

fn edge_average_luma(source: &Pixels, (w, h): (u32, u32)) -> f32 {
    let (mut sum, mut weight) = (0.0f64, 0.0f64);
    let (sx, sy) = ((w / 256).max(1) as usize, (h / 256).max(1) as usize);
    let mut add = |x: usize, y: usize| {
        let i = (y * w as usize + x) * 4;
        let a = source[i + 3] as f64 / 255.0;
        if a > 0.0 {
            let b = (source[i] as f64 / 255.0).min(a);
            let g = (source[i + 1] as f64 / 255.0).min(a);
            let r = (source[i + 2] as f64 / 255.0).min(a);
            sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            weight += a;
        }
    };
    for x in (0..w as usize).step_by(sx) {
        add(x, 0);
        if h > 1 {
            add(x, (h - 1) as usize);
        }
    }
    for y in (1..h.saturating_sub(1) as usize).step_by(sy) {
        add(0, y);
        if w > 1 {
            add((w - 1) as usize, y);
        }
    }
    if weight > 0.0 {
        (sum / weight).clamp(0.0, 1.0) as f32
    } else {
        0.5
    }
}

fn downsample_area(
    source: &Pixels,
    (sw, sh): (u32, u32),
    (gw, gh): (u32, u32),
    matte: f32,
    cancelled: &impl Fn() -> bool,
) -> Result<(Vec<[f32; 3]>, crate::byte_budget::Lease), BlurError> {
    let len = gw as usize * gh as usize;
    let (mut out, lease) = crate::blur::allocate::<[f32; 3]>(len)?;
    let norm = (255.0 * sw as f32 * sh as f32).recip();
    let interval = |cell, source, grid| {
        let (cell, source, grid) = (u64::from(cell), u64::from(source), u64::from(grid));
        let (lo, hi) = (cell * source, (cell + 1) * source);
        (lo / grid..hi.div_ceil(grid), move |pixel| {
            ((hi.min((pixel + 1) * grid)) - lo.max(pixel * grid)) as f32
        })
    };
    for gy in 0..gh {
        if cancelled() {
            return Err(BlurError::Cancelled);
        }
        let (ys, weight_y) = interval(gy, sh, gh);
        for gx in 0..gw {
            let (xs, weight_x) = interval(gx, sw, gw);
            let mut acc = [0.0f32; 3];
            for sy in ys.clone() {
                let row = sy as usize * sw as usize;
                let wy = weight_y(sy);
                for sx in xs.clone() {
                    let i = (row + sx as usize) * 4;
                    let weight = wy * weight_x(sx);
                    let a = source[i + 3];
                    // Premultiplied components are already straight RGB times coverage.
                    let inv = matte * f32::from(255 - a);
                    acc[0] += (f32::from(source[i + 2].min(a)) + inv) * weight;
                    acc[1] += (f32::from(source[i + 1].min(a)) + inv) * weight;
                    acc[2] += (f32::from(source[i].min(a)) + inv) * weight;
                }
            }
            out[gy as usize * gw as usize + gx as usize] = acc.map(|v| v * norm);
        }
    }
    Ok((out, lease))
}

fn condition_palette(cells: &mut [[f32; 3]]) {
    for rgb in cells {
        let y = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
        let luma = y.clamp(0.11, 0.89);
        let delta = [rgb[0] - y, rgb[1] - y, rgb[2] - y];
        let limit = delta.into_iter().fold(CHROMA_GAIN, |acc, d| {
            if d > 1e-5 {
                acc.min((1.0 - luma) / d)
            } else if d < -1e-5 {
                acc.min(luma / -d)
            } else {
                acc
            }
        });
        *rgb = [0, 1, 2].map(|c| (luma + delta[c] * limit).clamp(0.0, 1.0));
    }
}

fn build_padded_radial(
    small: &[[f32; 3]],
    (gw, gh): (u32, u32),
    (bw, bh): (u32, u32),
    cancelled: &impl Fn() -> bool,
) -> Result<Pixels, BlurError> {
    let (pw, ph) = (bw + BLUR_PAD * 2, bh + BLUR_PAD * 2);
    let (mut bytes, lease) = crate::blur::allocate::<u8>(pw as usize * ph as usize * 4)?;
    for py in 0..ph {
        if cancelled() {
            return Err(BlurError::Cancelled);
        }
        let v = (py.saturating_sub(BLUR_PAD).min(bh - 1) as f32 + 0.5) / bh as f32;
        let fy = (0.5 + (v - 0.5) * EDGE_EXPAND).clamp(0.0, 1.0) * (gh - 1) as f32;
        for px in 0..pw {
            let u = (px.saturating_sub(BLUR_PAD).min(bw - 1) as f32 + 0.5) / bw as f32;
            let fx = (0.5 + (u - 0.5) * EDGE_EXPAND).clamp(0.0, 1.0) * (gw - 1) as f32;
            let rgb = bilerp_grid((gw, gh), fx, fy, |gx, gy| {
                small[gy as usize * gw as usize + gx as usize]
            });
            let i = (py as usize * pw as usize + px as usize) * 4;
            bytes[i] = (rgb[2] * 255.0).round().clamp(0.0, 255.0) as u8;
            bytes[i + 1] = (rgb[1] * 255.0).round().clamp(0.0, 255.0) as u8;
            bytes[i + 2] = (rgb[0] * 255.0).round().clamp(0.0, 255.0) as u8;
            bytes[i + 3] = 255;
        }
    }
    Ok(Pixels::from_reserved(bytes, lease))
}

#[cfg(test)]
#[path = "beautify_backdrop_tests.rs"]
mod tests;
