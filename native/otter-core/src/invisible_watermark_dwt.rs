//! 2D Haar wavelet HL/LH subband differential blind watermark on 4×4 luminance patches.
//! High block density supports smaller pins while keeping frequency-band spreading.
use super::{permute, Error, Strength};

const DOMAIN: &[u8] = b"DWT4x4";

fn haar_forward_4x4(patch: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut rows = [[0.0f32; 4]; 4];
    for y in 0..4 {
        rows[y][0] = (patch[y][0] + patch[y][1]) * 0.5;
        rows[y][1] = (patch[y][2] + patch[y][3]) * 0.5;
        rows[y][2] = (patch[y][0] - patch[y][1]) * 0.5;
        rows[y][3] = (patch[y][2] - patch[y][3]) * 0.5;
    }
    let mut coef = [[0.0f32; 4]; 4];
    for x in 0..4 {
        coef[0][x] = (rows[0][x] + rows[1][x]) * 0.5;
        coef[1][x] = (rows[2][x] + rows[3][x]) * 0.5;
        coef[2][x] = (rows[0][x] - rows[1][x]) * 0.5;
        coef[3][x] = (rows[2][x] - rows[3][x]) * 0.5;
    }
    coef
}

fn haar_inverse_4x4(coef: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut rows = [[0.0f32; 4]; 4];
    for x in 0..4 {
        rows[0][x] = coef[0][x] + coef[2][x];
        rows[1][x] = coef[0][x] - coef[2][x];
        rows[2][x] = coef[1][x] + coef[3][x];
        rows[3][x] = coef[1][x] - coef[3][x];
    }
    let mut out = [[0.0f32; 4]; 4];
    for y in 0..4 {
        out[y][0] = rows[y][0] + rows[y][2];
        out[y][1] = rows[y][0] - rows[y][2];
        out[y][2] = rows[y][1] + rows[y][3];
        out[y][3] = rows[y][1] - rows[y][3];
    }
    out
}

fn step_size(strength: Strength) -> f32 {
    match strength {
        Strength::Gentle => 8.0,
        Strength::Standard => 14.0,
        Strength::Robust => 22.0,
    }
}

fn qim_target(value: f32, step: f32, bit: u8) -> f32 {
    let shift = if bit != 0 { step * 0.5 } else { 0.0 };
    ((value - shift) / step).round() * step + shift
}

fn qim_vote(value: f32, step: f32) -> f32 {
    -(value * std::f32::consts::PI * 2.0 / step).cos()
}

fn opaque_patches(pixels: &[u8], width: usize, height: usize) -> Vec<(usize, usize)> {
    let (px_count, py_count) = (width / 4, height / 4);
    let mut patches = Vec::with_capacity(px_count * py_count);
    for py in 0..py_count {
        for px in 0..px_count {
            let mut solid = true;
            'check: for dy in 0..4 {
                let row = ((py * 4 + dy) * width + px * 4) * 4;
                for dx in 0..4 {
                    if pixels[row + dx * 4 + 3] < 245 {
                        solid = false;
                        break 'check;
                    }
                }
            }
            if solid {
                patches.push((px * 4, py * 4));
            }
        }
    }
    patches
}

pub(super) fn embed(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    bits: &[u8],
    strength: Strength,
    key: &str,
) -> Result<(), Error> {
    let patches = opaque_patches(pixels, width, height);
    if patches.len() < bits.len() {
        return Err(Error::ImageTooSmall);
    }
    let order = permute(patches.len(), key, DOMAIN);
    let step_q = step_size(strength);
    for (slot, &patch_idx) in order.iter().enumerate() {
        let (x0, y0) = patches[patch_idx];
        let mut luma = [[0.0f32; 4]; 4];
        for dy in 0..4 {
            let row = ((y0 + dy) * width + x0) * 4;
            for dx in 0..4 {
                let b = f32::from(pixels[row + dx * 4]);
                let g = f32::from(pixels[row + dx * 4 + 1]);
                let r = f32::from(pixels[row + dx * 4 + 2]);
                luma[dy][dx] = 0.114 * b + 0.587 * g + 0.299 * r;
            }
        }
        let mut c = haar_forward_4x4(&luma);
        // HL subband lives at rows [0..2], cols [2..4]; LH subband lives at rows [2..4], cols [0..2].
        let hl = c[0][2] + c[1][3];
        let lh = c[2][0] + c[3][1];
        let diff = hl - lh;
        let bit = bits[slot % bits.len()];
        let target = qim_target(diff, step_q, bit);
        let adj = (target - diff) * 0.25;
        c[0][2] += adj;
        c[1][3] += adj;
        c[2][0] -= adj;
        c[3][1] -= adj;
        let rec = haar_inverse_4x4(&c);
        for dy in 0..4 {
            let row = ((y0 + dy) * width + x0) * 4;
            for dx in 0..4 {
                let delta = (rec[dy][dx] - luma[dy][dx]).round() as i32;
                let a = i32::from(pixels[row + dx * 4 + 3]);
                for ch in 0..3 {
                    let v = i32::from(pixels[row + dx * 4 + ch]) + delta;
                    pixels[row + dx * 4 + ch] = v.clamp(0, a) as u8;
                }
            }
        }
    }
    Ok(())
}

pub(super) fn extract(
    pixels: &[u8],
    width: usize,
    height: usize,
    strength: Strength,
    key: &str,
) -> Option<Vec<f32>> {
    let patches = opaque_patches(pixels, width, height);
    if patches.len() < 56 {
        return None;
    }
    let order = permute(patches.len(), key, DOMAIN);
    let step = step_size(strength);
    let mut votes = Vec::with_capacity(order.len());
    for patch_idx in order {
        let (x0, y0) = patches[patch_idx];
        let mut luma = [[0.0f32; 4]; 4];
        for dy in 0..4 {
            let row = ((y0 + dy) * width + x0) * 4;
            for dx in 0..4 {
                let b = f32::from(pixels[row + dx * 4]);
                let g = f32::from(pixels[row + dx * 4 + 1]);
                let r = f32::from(pixels[row + dx * 4 + 2]);
                luma[dy][dx] = 0.114 * b + 0.587 * g + 0.299 * r;
            }
        }
        let c = haar_forward_4x4(&luma);
        let diff = (c[0][2] + c[1][3]) - (c[2][0] + c[3][1]);
        votes.push(qim_vote(diff, step));
    }
    Some(votes)
}
