//! Temporary interaction frames: write content and borders with independent opacity into a premultiplied DIB together, without overwriting source images.
use super::*;
use crate::desktop::pin_border_style::Accent;

// Four independent 16-bit lanes (B, R, G, A); (v + (v >> 8)) >> 8
// for v = channel * alpha + 128 is exact rounded division by 255.
// The largest intermediate is 65407, so there is no cross-lane carry.
#[inline]
fn attenuate(pixel: [u8; 4], alpha: u8) -> [u8; 4] {
    const MASK: u64 = 0x00ff_00ff_00ff_00ff;
    let p = u64::from(u32::from_le_bytes(pixel));
    let lanes = (p | (p << 24)) & MASK;
    let v = lanes * u64::from(alpha) + 0x0080_0080_0080_0080;
    let scaled = ((v + ((v >> 8) & MASK)) >> 8) & MASK;
    ((scaled | (scaled >> 24)) as u32).to_le_bytes()
}

impl Bitmap {
    /// Keep the presentation limit on content, allowing only the existing 16px outer ring.
    pub fn padded(content: D2D_SIZE_U, padding: u32) -> Result<Self> {
        if padding > 16 {
            return Err(Error::new(E_INVALIDARG, "Invalid border padding"));
        }
        byte_count(content)?;
        let size = D2D_SIZE_U {
            width: content.width + 2 * padding,
            height: content.height + 2 * padding,
        };
        Self::allocate(size, size.width as usize * size.height as usize * 4)
    }

    /// Use the same two rings as complete interaction frames; never overwrite host content.
    pub fn border(size: D2D_SIZE_U, padding: u32, alpha: u8) -> Result<Self> {
        if padding > 16 || size.width <= 2 * padding || size.height <= 2 * padding {
            return Err(Error::new(E_INVALIDARG, "Invalid border geometry"));
        }
        let mut result = Self::padded(
            D2D_SIZE_U {
                width: size.width - 2 * padding,
                height: size.height - 2 * padding,
            },
            padding,
        )?;
        result.fill_border(padding, alpha);
        Ok(result)
    }

    /// The caller owns a fresh DIB or has already drained GDI after EndDraw.
    pub fn fill_border(&mut self, padding: u32, alpha: u8) {
        self.accent_border(padding, alpha, Accent::Idle);
    }
    pub(crate) fn accent_border(&mut self, padding: u32, alpha: u8, accent: Accent) {
        let size = self.size;
        assert!(padding <= 16 && size.width > 2 * padding && size.height > 2 * padding);
        let (outer, dark, light) = accent.rings(alpha, padding);
        unsafe {
            let output = std::slice::from_raw_parts_mut(
                self._bits.as_ptr().cast::<[u8; 4]>(),
                self._lease.bytes() / 4,
            );
            for (y, row) in output.chunks_exact_mut(size.width as usize).enumerate() {
                let edge = y.min(size.height as usize - 1 - y);
                if edge < outer as usize {
                    row.fill(dark);
                } else {
                    let len = row.len();
                    row[..outer as usize].fill(dark);
                    row[len - outer as usize..].fill(dark);
                    if edge < padding as usize {
                        row[outer as usize..len - outer as usize].fill(light);
                    } else {
                        row[outer as usize..padding as usize].fill(light);
                        row[len - padding as usize..len - outer as usize].fill(light);
                    }
                }
            }
        }
    }
    pub fn framed(&self, padding: u32, opacity: f32, border: bool) -> Result<Self> {
        if !opacity.is_finite() || !(0.0..=1.0).contains(&opacity) {
            return Err(Error::new(E_INVALIDARG, "Invalid zoom frame decoration"));
        }
        let mut result = Self::padded(self.size, padding)?;
        if border {
            result.fill_border(padding, crate::desktop::pin_border_style::alpha(opacity));
        }
        let size = result.size;
        unsafe {
            GdiFlush().ok()?;
            let source = std::slice::from_raw_parts(
                self._bits.as_ptr().cast::<[u8; 4]>(),
                (self.size.width * self.size.height) as usize,
            );
            let output = std::slice::from_raw_parts_mut(
                result._bits.as_ptr().cast::<[u8; 4]>(),
                (size.width * size.height) as usize,
            );
            let alpha = (opacity * 255.0).round() as u8;
            for (y, row) in output.chunks_exact_mut(size.width as usize).enumerate() {
                if y < padding as usize || y >= (size.height - padding) as usize {
                    continue;
                }
                let start = (y - padding as usize) * self.size.width as usize;
                let source = &source[start..start + self.size.width as usize];
                let content = &mut row[padding as usize..(size.width - padding) as usize];
                if alpha == 255 {
                    content.copy_from_slice(source);
                } else if alpha == 0 {
                    content.fill([0; 4]);
                } else {
                    for (pixel, src) in content.iter_mut().zip(source) {
                        *pixel = attenuate(*src, alpha);
                    }
                }
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_opacity_matches_every_channel_at_every_alpha() {
        for alpha in 0..=255u8 {
            for b in 0..=255u8 {
                let src = [b, !b, b.rotate_left(3), b.wrapping_add(127)];
                assert_eq!(
                    attenuate(src, alpha),
                    src.map(|c| ((u32::from(c) * u32::from(alpha) + 127) / 255) as u8),
                    "pixel={src:?} alpha={alpha}"
                );
            }
        }
    }

    #[test]
    #[ignore = "manual paired 4K CPU measurement; not screen latency"]
    fn preview_opacity_4k_kernel() {
        use std::{hint::black_box, time::Instant};
        const LEN: usize = 3840 * 2160;
        let _budget = crate::pixels::reserve(LEN * 12).unwrap();
        let source = (0..LEN)
            .map(|i| (i as u32).wrapping_mul(2654435761).to_le_bytes())
            .collect::<Vec<_>>();
        let mut baseline = vec![[0u8; 4]; LEN];
        let mut candidate = baseline.clone();
        let mut timings = [Vec::new(), Vec::new()];
        for i in 0..6 {
            for path in [i % 2, 1 - i % 2] {
                let alpha = black_box(153u8);
                let start = Instant::now();
                if path == 0 {
                    for (dst, src) in baseline.iter_mut().zip(&source) {
                        *dst = src.map(|c| ((u32::from(c) * u32::from(alpha) + 127) / 255) as u8);
                    }
                } else {
                    for (dst, src) in candidate.iter_mut().zip(&source) {
                        *dst = attenuate(*src, alpha);
                    }
                }
                if i != 0 {
                    timings[path].push(start.elapsed().as_micros());
                }
            }
            assert!(baseline == candidate);
        }
        for sample in &mut timings {
            sample.sort_unstable();
        }
        println!(
            "preview-opacity 3840x2160 alpha=153 scalar_median_us={} packed_median_us={}",
            timings[0][2], timings[1][2]
        );
    }
    #[test]
    fn stationary_border_matches_preview_edges_byte_for_byte() {
        for padding in [1, 2, 3, 8, 16] {
            for opacity in [0.0, 0.3, 0.5, 1.0] {
                let source = Bitmap::new(D2D_SIZE_U {
                    width: 7,
                    height: 5,
                })
                .unwrap();
                let preview = source.framed(padding, opacity, true).unwrap();
                let border = Bitmap::border(
                    preview.size,
                    padding,
                    crate::desktop::pin_border_style::alpha(opacity),
                )
                .unwrap();
                assert_eq!(preview.pixels(), border.pixels());
            }
        }
    }
    #[test]
    fn border_tracks_half_opacity_floor_and_content_is_premultiplied_once() {
        let source = Bitmap::new(D2D_SIZE_U {
            width: 2,
            height: 1,
        })
        .unwrap();
        unsafe {
            std::ptr::copy_nonoverlapping(
                [20u8, 40, 60, 128, 0, 0, 0, 0].as_ptr(),
                source._bits.as_ptr(),
                8,
            );
        }
        let framed = source.framed(2, 0.5, true).unwrap();
        let pixels = framed.pixels();
        assert_eq!(pixels[2 * 6 + 2], [10, 20, 30, 64]);
        assert_eq!(pixels[2 * 6 + 3], [0; 4]);
        for (i, pixel) in pixels.iter().enumerate() {
            if i != 14 && i != 15 {
                let outer = matches!(i % 6, 0 | 5) || matches!(i / 6, 0 | 4);
                assert_eq!(*pixel, if outer { [9, 8, 8, 86] } else { [191; 4] });
            }
        }
        assert_eq!(source.pixels()[0], [20, 40, 60, 128]);
        assert_eq!(source.framed(2, 1.0, false).unwrap().pixels()[0], [0; 4]);
        assert!(source.framed(17, 1.0, true).is_err());
    }
    #[test]
    fn double_ring_changes_only_decoration_on_hover_and_activation() {
        let mut bmp = Bitmap::border(
            D2D_SIZE_U {
                width: 8,
                height: 8,
            },
            3,
            255,
        )
        .unwrap();
        for (accent, inner) in [
            (Accent::Idle, [255; 4]),
            (Accent::Hover, [141, 255, 233, 255]),
            (Accent::Editing, [56, 255, 217, 255]),
        ] {
            bmp.accent_border(3, 255, accent);
            let pixels = bmp.pixels();
            assert_eq!(pixels[0], [12, 11, 11, 115]);
            assert_eq!(pixels[2 * 8 + 2], inner);
            assert_eq!(pixels[3 * 8 + 3], [0; 4]);
        }
    }
}
