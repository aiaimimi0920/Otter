//! Scale-invariant optical content-gravity padding adjustment for Beautify Auto-Balance.
//! Computes subtle card-centering offsets from internal screenshot margins without changing
//! the outer aspect-ratio canvas dimensions so preview and full-resolution exports match.
use crate::beautify_layout::{Canvas, Ratio};

const MAX_SHIFT_RATIO: f64 = 0.35;
const GRID: usize = 64;
const DIFF_THRESHOLD: i32 = 36;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BalanceOffset {
    pub dx: i32,
    pub dy: i32,
}

fn median_channel(samples: &[[u8; 4]], ch: usize) -> u8 {
    let mut vals = [0u8; 8];
    let n = samples.len().min(8);
    for i in 0..n {
        vals[i] = samples[i][ch];
    }
    vals[..n].sort_unstable();
    vals[n / 2]
}

fn pixel_at(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
    [
        pixels[idx],
        pixels[idx + 1],
        pixels[idx + 2],
        pixels[idx + 3],
    ]
}

/// Compute scale-invariant optical balance offsets `(dx, dy)` in output pixels.
/// Positive `dx` shifts the card right (giving cramped left content more outer breathing room).
pub fn compute_balance_offset(
    pixels: &[u8],
    width: u32,
    height: u32,
    base_padding: u32,
) -> BalanceOffset {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4));
    if base_padding == 0 || width < 8 || height < 8 || expected != Some(pixels.len()) {
        return BalanceOffset::default();
    }
    let (mx, my) = (width - 1, height - 1);
    let perimeter = [
        pixel_at(pixels, width, 0, 0),
        pixel_at(pixels, width, mx / 2, 0),
        pixel_at(pixels, width, mx, 0),
        pixel_at(pixels, width, 0, my / 2),
        pixel_at(pixels, width, mx, my / 2),
        pixel_at(pixels, width, 0, my),
        pixel_at(pixels, width, mx / 2, my),
        pixel_at(pixels, width, mx, my),
    ];
    let bg = [
        median_channel(&perimeter, 0),
        median_channel(&perimeter, 1),
        median_channel(&perimeter, 2),
        median_channel(&perimeter, 3),
    ];

    let cols = (width as usize).min(GRID);
    let rows = (height as usize).min(GRID);
    let mut min_c = cols;
    let mut max_c = 0usize;
    let mut min_r = rows;
    let mut max_r = 0usize;
    let mut any = false;

    for r in 0..rows {
        let sy = (((r as f64 + 0.5) / rows as f64) * height as f64)
            .floor()
            .clamp(0.0, my as f64) as u32;
        for c in 0..cols {
            let sx = (((c as f64 + 0.5) / cols as f64) * width as f64)
                .floor()
                .clamp(0.0, mx as f64) as u32;
            let p = pixel_at(pixels, width, sx, sy);
            let dist = (i32::from(p[0]) - i32::from(bg[0])).abs()
                + (i32::from(p[1]) - i32::from(bg[1])).abs()
                + (i32::from(p[2]) - i32::from(bg[2])).abs()
                + (i32::from(p[3]) - i32::from(bg[3])).abs();
            if dist > DIFF_THRESHOLD {
                any = true;
                min_c = min_c.min(c);
                max_c = max_c.max(c);
                min_r = min_r.min(r);
                max_r = max_r.max(r);
            }
        }
    }
    if !any {
        return BalanceOffset::default();
    }

    let in_left = min_c as f64 / cols as f64;
    let in_right = (cols - 1 - max_c) as f64 / cols as f64;
    let in_top = min_r as f64 / rows as f64;
    let in_bottom = (rows - 1 - max_r) as f64 / rows as f64;

    let max_shift = (base_padding as f64 * MAX_SHIFT_RATIO).floor();
    let dx = ((in_right - in_left) * 0.5 * width as f64)
        .clamp(-max_shift, max_shift)
        .round() as i32;
    let dy = ((in_bottom - in_top) * 0.5 * height as f64)
        .clamp(-max_shift, max_shift)
        .round() as i32;
    BalanceOffset { dx, dy }
}

/// Fit the beautify canvas and apply optical balance offsets while keeping outer dimensions
/// identical to `Canvas::fit` and clamping the card safely inside the canvas.
pub fn fit_balanced(
    source: (u32, u32),
    padding: u32,
    header: u32,
    ratio: Ratio,
    offset: BalanceOffset,
) -> Option<Canvas> {
    let mut canvas = Canvas::fit(source, padding, header, ratio)?;
    let max_left = canvas.width.saturating_sub(source.0);
    let min_top = header;
    let max_top = canvas.height.saturating_sub(source.1);
    let left = (i64::from(canvas.left) + i64::from(offset.dx)).clamp(0, i64::from(max_left)) as u32;
    let top = (i64::from(canvas.top) + i64::from(offset.dy))
        .clamp(i64::from(min_top), i64::from(max_top)) as u32;
    canvas.left = left;
    canvas.top = top;
    Some(canvas)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_image(w: u32, h: u32, rect: Option<(u32, u32, u32, u32)>) -> Vec<u8> {
        let mut buf = vec![240u8; (w * h * 4) as usize];
        for px in buf.chunks_exact_mut(4) {
            px[3] = 255;
        }
        if let Some((x0, y0, x1, y1)) = rect {
            for y in y0..y1.min(h) {
                for x in x0..x1.min(w) {
                    let i = ((y * w + x) * 4) as usize;
                    buf[i] = 20;
                    buf[i + 1] = 20;
                    buf[i + 2] = 20;
                    buf[i + 3] = 255;
                }
            }
        }
        buf
    }

    #[test]
    fn left_heavy_content_shifts_card_right_and_is_scale_invariant() {
        let full = make_image(400, 200, Some((10, 40, 160, 160)));
        let half = make_image(200, 100, Some((5, 20, 80, 80)));
        let off_full = compute_balance_offset(&full, 400, 200, 48);
        let off_half = compute_balance_offset(&half, 200, 100, 24);
        assert!(off_full.dx > 0, "left-heavy content should shift right");
        assert_eq!(off_full.dy, 0);
        assert!((off_full.dx as f64 * 0.5 - off_half.dx as f64).abs() <= 1.0);
    }

    #[test]
    fn uniform_and_symmetric_images_remain_centered_and_preserve_canvas_size() {
        let blank = make_image(200, 100, None);
        assert_eq!(
            compute_balance_offset(&blank, 200, 100, 48),
            BalanceOffset::default()
        );
        let sym = make_image(200, 100, Some((50, 25, 150, 75)));
        let off = compute_balance_offset(&sym, 200, 100, 48);
        assert!(off.dx.abs() <= 1 && off.dy.abs() <= 1);
        let base = Canvas::fit((200, 100), 48, 28, Ratio::Landscape).unwrap();
        let bal = fit_balanced(
            (200, 100),
            48,
            28,
            Ratio::Landscape,
            BalanceOffset { dx: 12, dy: -6 },
        )
        .unwrap();
        assert_eq!((bal.width, bal.height), (base.width, base.height));
        assert_eq!(bal.left, base.left + 12);
        assert_eq!(bal.top, base.top - 6);
    }
}
