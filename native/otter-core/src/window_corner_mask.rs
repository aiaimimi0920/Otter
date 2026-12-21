//! Antialiased 4x4 supersampled rounded-corner alpha masking for clean transparent window capture
//! on top-down 32bpp premultiplied BGRA buffers.
use crate::viewport::checked_image_bytes;

/// Return `true` if any pixel in a 32bpp BGRA buffer has `alpha < 255`.
pub fn has_transparency(pixels: &[u8]) -> bool {
    pixels.chunks_exact(4).any(|px| px[3] < 255)
}

fn corner_coverage(x: u32, y: u32, width: u32, height: u32, radius: f32) -> f32 {
    let r = radius.min(width.min(height) as f32 * 0.5);
    if r <= 0.0
        || ((x as f32) >= r && ((width - 1 - x) as f32) >= r)
        || ((y as f32) >= r && ((height - 1 - y) as f32) >= r)
    {
        return 1.0;
    }
    let wf = width as f32;
    let hf = height as f32;
    let r2 = r * r;
    let mut hits = 0u32;
    for sy in 0..4 {
        for sx in 0..4 {
            let px = x as f32 + (sx as f32 + 0.5) * 0.25;
            let py = y as f32 + (sy as f32 + 0.5) * 0.25;
            let cx = px.clamp(r, wf - r);
            let cy = py.clamp(r, hf - r);
            let dx = px - cx;
            let dy = py - cy;
            if dx * dx + dy * dy <= r2 {
                hits += 1;
            }
        }
    }
    hits as f32 / 16.0
}

/// Apply antialiased rounded-corner alpha masking in place on a top-down 32bpp premultiplied BGRA
/// image, clearing pixels outside the rounded corners strictly to `[0, 0, 0, 0]`.
pub fn apply_rounded_corner_alpha(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    radius_px: f32,
) -> bool {
    if width == 0
        || height == 0
        || !radius_px.is_finite()
        || checked_image_bytes(width, height) != Some(pixels.len())
    {
        return false;
    }
    if radius_px <= 0.0 {
        return true;
    }
    let r = radius_px.min(width.min(height) as f32 * 0.5);
    let band = (r.ceil() as u32).min(width).min(height);
    let stride = width as usize * 4;
    let mask_row = |pixels: &mut [u8], y: u32| {
        let row = &mut pixels[y as usize * stride..(y as usize + 1) * stride];
        let mut apply_x = |x: u32| {
            let cov = corner_coverage(x, y, width, height, r);
            if cov >= 1.0 {
                return;
            }
            let off = x as usize * 4;
            if cov <= 0.0 {
                row[off..off + 4].fill(0);
            } else {
                for ch in &mut row[off..off + 4] {
                    *ch = (f32::from(*ch) * cov).round().clamp(0.0, 255.0) as u8;
                }
                let a = row[off + 3];
                for ch in &mut row[off..off + 3] {
                    if *ch > a {
                        *ch = a;
                    }
                }
            }
        };
        for x in 0..band {
            apply_x(x);
        }
        let right_start = width.saturating_sub(band).max(band);
        for x in right_start..width {
            apply_x(x);
        }
    };
    for y in 0..band {
        mask_row(pixels, y);
    }
    let bottom_start = height.saturating_sub(band).max(band);
    for y in bottom_start..height {
        mask_row(pixels, y);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_corner_mask_clears_four_corners_and_preserves_interior() {
        let (w, h) = (32u32, 32u32);
        let mut buf = [200u8, 150, 100, 255].repeat((w * h) as usize);
        assert!(!has_transparency(&buf));
        assert!(apply_rounded_corner_alpha(&mut buf, w, h, 8.0));
        assert!(has_transparency(&buf));
        for (x, y) in [(0, 0), (31, 0), (0, 31), (31, 31)] {
            let off = (y * w + x) as usize * 4;
            assert_eq!(&buf[off..off + 4], &[0, 0, 0, 0], "corner ({x},{y})");
        }
        let center = (16 * w + 16) as usize * 4;
        assert_eq!(&buf[center..center + 4], &[200, 150, 100, 255]);
        // Every pixel obeys premultiplied invariant (rgb <= a).
        assert!(buf
            .chunks_exact(4)
            .all(|px| px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]));
    }
}
