//! 8×8 2D DCT-II / IDCT-III mid-frequency differential luminance watermark.
//! Modulates symmetric pair (2,3) vs (3,2) so payload survives JPEG / lossy WebP quantization.
use super::{permute, Error, Strength};
use std::f32::consts::PI;

const DOMAIN: &[u8] = b"DCT8x8";

fn basis() -> [[f32; 8]; 8] {
    let mut t = [[0.0f32; 8]; 8];
    let mut u = 0;
    while u < 8 {
        let scale = if u == 0 {
            (1.0f32 / 8.0).sqrt()
        } else {
            (2.0f32 / 8.0).sqrt()
        };
        let mut x = 0;
        while x < 8 {
            t[u][x] = scale * (((2 * x + 1) * u) as f32 * PI / 16.0).cos();
            x += 1;
        }
        u += 1;
    }
    t
}

fn dct8x8(block: &[[f32; 8]; 8], t: &[[f32; 8]; 8]) -> [[f32; 8]; 8] {
    let mut tmp = [[0.0f32; 8]; 8];
    for r in 0..8 {
        for u in 0..8 {
            let mut sum = 0.0;
            for x in 0..8 {
                sum += t[u][x] * block[r][x];
            }
            tmp[r][u] = sum;
        }
    }
    let mut out = [[0.0f32; 8]; 8];
    for u in 0..8 {
        for v in 0..8 {
            let mut sum = 0.0;
            for y in 0..8 {
                sum += t[u][y] * tmp[y][v];
            }
            out[u][v] = sum;
        }
    }
    out
}

fn idct8x8(freq: &[[f32; 8]; 8], t: &[[f32; 8]; 8]) -> [[f32; 8]; 8] {
    let mut tmp = [[0.0f32; 8]; 8];
    for y in 0..8 {
        for v in 0..8 {
            let mut sum = 0.0;
            for u in 0..8 {
                sum += t[u][y] * freq[u][v];
            }
            tmp[y][v] = sum;
        }
    }
    let mut out = [[0.0f32; 8]; 8];
    for y in 0..8 {
        for x in 0..8 {
            let mut sum = 0.0;
            for v in 0..8 {
                sum += tmp[y][v] * t[v][x];
            }
            out[y][x] = sum;
        }
    }
    out
}

fn step_size(strength: Strength) -> f32 {
    match strength {
        Strength::Gentle => 12.0,
        Strength::Standard => 18.0,
        Strength::Robust => 28.0,
    }
}

fn qim_target(value: f32, step: f32, bit: u8) -> f32 {
    let shift = if bit != 0 { step * 0.5 } else { 0.0 };
    let period = step;
    ((value - shift) / period).round() * period + shift
}

fn qim_vote(value: f32, step: f32) -> f32 {
    // Cosine phase in [-1, 1]: -1 at multiples of `step` (bit 0), +1 at half-steps (bit 1).
    -(value * std::f32::consts::PI * 2.0 / step).cos()
}

fn opaque_blocks(pixels: &[u8], width: usize, height: usize) -> Vec<(usize, usize)> {
    let (bx_count, by_count) = (width / 8, height / 8);
    let mut blocks = Vec::with_capacity(bx_count * by_count);
    for by in 0..by_count {
        for bx in 0..bx_count {
            let mut solid = true;
            'check: for dy in 0..8 {
                let row = ((by * 8 + dy) * width + bx * 8) * 4;
                for dx in 0..8 {
                    if pixels[row + dx * 4 + 3] < 245 {
                        solid = false;
                        break 'check;
                    }
                }
            }
            if solid {
                blocks.push((bx * 8, by * 8));
            }
        }
    }
    blocks
}

pub(super) fn embed(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    bits: &[u8],
    strength: Strength,
    key: &str,
) -> Result<(), Error> {
    let blocks = opaque_blocks(pixels, width, height);
    if blocks.len() < bits.len() {
        return Err(Error::ImageTooSmall);
    }
    let order = permute(blocks.len(), key, DOMAIN);
    let t = basis();
    let step = step_size(strength);
    for (slot, &block_idx) in order.iter().enumerate() {
        let (x0, y0) = blocks[block_idx];
        let mut luma = [[0.0f32; 8]; 8];
        for dy in 0..8 {
            let row = ((y0 + dy) * width + x0) * 4;
            for dx in 0..8 {
                let b = f32::from(pixels[row + dx * 4]);
                let g = f32::from(pixels[row + dx * 4 + 1]);
                let r = f32::from(pixels[row + dx * 4 + 2]);
                luma[dy][dx] = (0.114 * b + 0.587 * g + 0.299 * r) - 128.0;
            }
        }
        let mut freq = dct8x8(&luma, &t);
        let bit = bits[slot % bits.len()];
        let diff = freq[2][3] - freq[3][2];
        let target = qim_target(diff, step, bit);
        let adj = (target - diff) * 0.5;
        freq[2][3] += adj;
        freq[3][2] -= adj;
        let rec = idct8x8(&freq, &t);
        for dy in 0..8 {
            let row = ((y0 + dy) * width + x0) * 4;
            for dx in 0..8 {
                let delta = (rec[dy][dx] - luma[dy][dx]).round() as i32;
                let a = i32::from(pixels[row + dx * 4 + 3]);
                for c in 0..3 {
                    let v = i32::from(pixels[row + dx * 4 + c]) + delta;
                    pixels[row + dx * 4 + c] = v.clamp(0, a) as u8;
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
    let blocks = opaque_blocks(pixels, width, height);
    if blocks.len() < 56 {
        return None;
    }
    let order = permute(blocks.len(), key, DOMAIN);
    let t = basis();
    let step = step_size(strength);
    let mut votes = Vec::with_capacity(order.len());
    for block_idx in order {
        let (x0, y0) = blocks[block_idx];
        let mut luma = [[0.0f32; 8]; 8];
        for dy in 0..8 {
            let row = ((y0 + dy) * width + x0) * 4;
            for dx in 0..8 {
                let b = f32::from(pixels[row + dx * 4]);
                let g = f32::from(pixels[row + dx * 4 + 1]);
                let r = f32::from(pixels[row + dx * 4 + 2]);
                luma[dy][dx] = (0.114 * b + 0.587 * g + 0.299 * r) - 128.0;
            }
        }
        let freq = dct8x8(&luma, &t);
        votes.push(qim_vote(freq[2][3] - freq[3][2], step));
    }
    Some(votes)
}
