//! Relax the colour guide without mixing channels or changing alpha.
use super::{InpaintError, PixelRect, DENSE_SIDE};

pub(super) enum Seed {
    Projected,
    Crossing,
    Field,
}

// Spread B, R and G into 16-bit lanes. Even four whites plus rounding
// fit in ten bits. Mask after each division, before the next rounded mix.
#[inline]
fn uniform(out: &[u8], i: usize, dx: usize, dy: usize, projected: bool) -> u32 {
    const ONES: u64 = 0x0001_0001_0001;
    const MASK: u64 = ONES * 255;
    let read = |k: usize| {
        let pixel = u64::from(u32::from_le_bytes(out[k..k + 4].try_into().unwrap()));
        (pixel & 0xff00ff) | ((pixel & 0xff00) << 24)
    };
    let sum = read(i - dx) + read(i + dx) + read(i - dy) + read(i + dy);
    let mut mean = ((sum + 2 * ONES) >> 2) & MASK;
    if projected {
        mean = ((mean + read(i) + ONES) >> 1) & MASK;
    }
    (mean | (mean >> 24)) as u32
}

// Coarse-to-fine relaxation anchors the colour guide to the immediate known
// perimeter instead of dragging a distant shadow across the entire patch.
// The future accumulation buffer holds one simultaneous update and the initial
// fit. No extra image-sized allocation or directional scan bias.
pub(super) fn relax_guide(
    out: &mut [u8],
    pitch: usize,
    origin: usize,
    target: PixelRect,
    seed: Seed,
    scratch: &mut [[u32; 4]],
    cancelled: &dyn Fn() -> bool,
) -> Result<(), InpaintError> {
    let (w, h) = (target.width, target.height);
    let projected = matches!(seed, Seed::Projected);
    let keep_fit = !projected && w.max(h) <= DENSE_SIDE;
    let steps: &[usize] = if projected {
        &[2, 1]
    } else if matches!(seed, Seed::Crossing) {
        // The slant will supply the broad structure; relax only the seams.
        &[4, 2, 1]
    } else if keep_fit {
        &[16, 8, 4, 2, 1]
    } else {
        // On wider gaps the initial field can carry long streaks. Reach
        // farther from the perimeter instead of mixing that fit back in.
        &[32, 16, 8, 4, 2, 1]
    };
    for &step in steps {
        if cancelled() {
            return Err(InpaintError::Cancelled);
        }
        for y in 0..h {
            let (up, down) = ((y + 1).min(step), (h - y).min(step));
            for x in 0..w {
                let (left, right) = ((x + 1).min(step), (w - x).min(step));
                let i = (origin + y * pitch + x) * 4;
                let state = &mut scratch[y * w + x];
                if keep_fit && step == steps[0] {
                    state[3] = u32::from_le_bytes(out[i..i + 4].try_into().unwrap());
                }
                // Equal arms cover most of each pass. The last small-mask
                // pass additionally clamps against the original field.
                if up == step
                    && down == step
                    && left == step
                    && right == step
                    && !(keep_fit && step == 1)
                {
                    state[0] = uniform(out, i, step * 4, pitch * step * 4, projected);
                    continue;
                }
                let mut channels = [0u8; 4];
                // Non-uniform four-neighbour Laplace stencil: clamp each
                // arm at the first known pixel and give shorter arms more weight.
                let a = up * down * (up + down);
                let b = left * right * (left + right);
                let scale = a * (left + right) + b * (up + down);
                for c in 0..3 {
                    let k = i + c;
                    let l = out[k - left * 4] as usize;
                    let r = out[k + right * 4] as usize;
                    let u = out[k - up * pitch * 4] as usize;
                    let d = out[k + down * pitch * 4] as usize;
                    let mean = if step == 1 {
                        (l + r + u + d + 2) / 4
                    } else {
                        (a * (right * l + left * r) + b * (down * u + up * d) + scale / 2) / scale
                    };
                    let value = if projected {
                        (mean + out[k] as usize).div_ceil(2)
                    } else if keep_fit && step == 1 {
                        // Keep some broad shading, but cap inherited streaks at 8 levels.
                        let initial = state[3].to_le_bytes()[c] as usize;
                        (3 * mean + initial.clamp(mean.saturating_sub(32), mean + 32) + 2) / 4
                    } else {
                        mean
                    };
                    channels[c] = value as u8;
                }
                state[0] = u32::from_le_bytes(channels);
            }
        }
        for (y, row) in scratch.chunks_exact(w).enumerate() {
            let start = (origin + y * pitch) * 4;
            for (p, s) in out[start..].chunks_exact_mut(4).zip(row) {
                p[..3].copy_from_slice(&s[0].to_le_bytes()[..3]);
            }
        }
    }
    scratch.fill([0; 4]);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn uniform_matches_independent_channels_and_two_rounding_steps() {
        let mut pixels = [0u8; 36];
        for seed in 0..=255u8 {
            for (k, p) in pixels.chunks_exact_mut(4).enumerate() {
                let n = k as u8;
                p.copy_from_slice(&[seed.wrapping_add(n), 255 - seed, seed.wrapping_mul(n), n]);
            }
            for projected in [false, true] {
                let result = super::uniform(&pixels, 16, 4, 12, projected).to_le_bytes();
                for c in 0..3 {
                    let sum = [4, 12, 20, 28]
                        .into_iter()
                        .map(|i| u16::from(pixels[i + c]))
                        .sum::<u16>();
                    let mean = (sum + 2) / 4;
                    let expected = if projected {
                        (mean + u16::from(pixels[16 + c])).div_ceil(2)
                    } else {
                        mean
                    };
                    assert_eq!(
                        result[c], expected as u8,
                        "seed={seed}, projected={projected}, channel={c}"
                    );
                }
            }
        }
    }
}
