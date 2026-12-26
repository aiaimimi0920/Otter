//! Bounded horizontal/vertical run scans. The locked rxing build has no 1D proc macro.
use otter_core::{native_ocr_codes::DecodedCode, pixels, viewport::checked_image_bytes};
use std::sync::atomic::{AtomicBool, Ordering};
#[path = "native_barcode_symbols.rs"]
mod symbols;

/// Build a budgeted grayscale `Luma8` buffer downscaled so `max(w, h) <= max_edge`.
pub fn build_luma(
    width: u32,
    height: u32,
    pbgra: &[u8],
    cancel: &AtomicBool,
) -> Option<(u32, u32, Vec<u8>, otter_core::byte_budget::Lease)> {
    if width == 0 || height == 0 || checked_image_bytes(width, height) != Some(pbgra.len()) {
        return None;
    }
    let max_edge = 1600u32;
    let max_e = f64::from(width.max(height)).max(f64::from(max_edge));
    let ratio = max_e / f64::from(max_edge);
    let dw = (f64::from(width) / ratio).round().max(1.0) as u32;
    let dh = (f64::from(height) / ratio).round().max(1.0) as u32;
    let budget = (dw as usize).checked_mul(dh as usize)?.checked_mul(8)?;
    let lease = pixels::reserve(budget)?;
    let mut luma = Vec::with_capacity((dw * dh) as usize);
    let sw = u64::from(width);
    let sh = u64::from(height);
    for y in 0..dh {
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        let sy = (u64::from(y) * sh / u64::from(dh)).min(sh - 1);
        for x in 0..dw {
            let sx = (u64::from(x) * sw / u64::from(dw)).min(sw - 1);
            let i = (sy * sw + sx) as usize * 4;
            let p = &pbgra[i..i + 4];
            let gray =
                (77 * u32::from(p[2]) + 150 * u32::from(p[1]) + 29 * u32::from(p[0]) + 128) >> 8;
            // Composite transparent pixels over white so dark modules remain legible.
            luma.push((gray + 255 - u32::from(p[3])).min(255) as u8);
        }
    }
    Some((dw, dh, luma, lease))
}

/// Input is already bounded and budgeted by the host's shared luminance pass.
pub fn linear(
    luma: &[u8],
    w: usize,
    h: usize,
    scale: [f32; 2],
    cancel: &AtomicBool,
    output: &mut Vec<DecodedCode>,
) {
    if w.min(h) == 0 || w.max(h) > 1600 || w * h != luma.len() {
        return;
    }
    for vertical in [false, true] {
        let (width, height) = if vertical { (h, w) } else { (w, h) };
        if width < 46 {
            continue;
        }
        let mut samples = Vec::with_capacity(width);
        let mut runs = Vec::with_capacity(width);
        for step in 0..height.min(64) {
            if cancel.load(Ordering::Acquire) || output.len() >= 16 {
                return;
            }
            let row = (height / 2 + step * height / height.min(64)) % height;
            samples.clear();
            samples
                .extend((0..width).map(|x| luma[if vertical { x * w + row } else { row * w + x }]));
            let lo = *samples.iter().min().unwrap();
            let hi = *samples.iter().max().unwrap();
            if hi - lo < 36 {
                continue;
            }
            let threshold = lo + (hi - lo) / 2;
            for reverse in [false, true] {
                if reverse {
                    samples.reverse();
                }
                runs.clear();
                let mut start = 0;
                let mut black = false;
                for (i, &sample) in samples.iter().enumerate() {
                    if (sample <= threshold) != black {
                        runs.push(i - start);
                        start = i;
                        black = !black;
                    }
                }
                runs.push(width - start);
                let mut x = 0;
                for i in (0..runs.len().saturating_sub(25)).step_by(2) {
                    x += runs[i];
                    let left = x;
                    x += runs[i + 1];
                    if runs[i] < 5 || runs[i] < runs[i + 1] * 2 {
                        continue;
                    }
                    let bars = &runs[i + 1..];
                    let Some((format, text, n)) = symbols::decode(bars) else {
                        continue;
                    };
                    if output.iter().any(|c| c.format == format && c.text == text) {
                        continue;
                    }
                    let span = bars[..n].iter().sum::<usize>();
                    let start = if reverse { width - left - span } else { left };
                    let mut b = [start as f32, row as f32, span as f32, 1.];
                    if vertical {
                        b.swap(0, 1);
                        b.swap(2, 3);
                    }
                    for (idx, v) in b.iter_mut().enumerate() {
                        *v *= scale[idx % 2];
                    }
                    output.push(DecodedCode {
                        format: format.into(),
                        text,
                        bounds: Some(b),
                    });
                    if output.len() >= 16 {
                        return;
                    }
                }
            }
        }
    }
}
#[cfg(test)]
#[path = "native_barcode_tests.rs"]
mod tests;
