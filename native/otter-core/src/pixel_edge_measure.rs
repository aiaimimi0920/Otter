//! Pixel ruler geometry in final display pixels, independent of zoom and DPI.
//! Callers must supply the settled, flattened PBGRA output, not an editor layer.

/// Inclusive endpoints of two perpendicular runs through the hovered pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Runs {
    pub left: u32,
    pub right: u32,
    pub top: u32,
    pub bottom: u32,
}

impl Runs {
    pub fn size(self) -> [u32; 2] {
        [self.right - self.left + 1, self.bottom - self.top + 1]
    }
}

/// A borrowed, tightly packed surface. No history, original, or fallback source.
pub struct Surface<'a> {
    pixels: &'a [u8],
    width: u32,
    height: u32,
}

impl<'a> Surface<'a> {
    pub fn from_flattened_pbgra(pixels: &'a [u8], width: u32, height: u32) -> Option<Self> {
        let len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if width == 0 || height == 0 || pixels.len() != len {
            return None;
        }
        Some(Self {
            pixels,
            width,
            height,
        })
    }

    fn pixel(&self, x: u32, y: u32) -> &[u8] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        &self.pixels[i..i + 4]
    }

    /// Compare every candidate to the seed, not its neighbor: slow gradients
    /// may exceed tolerance even when no individual step does. Alpha counts.
    pub fn measure(&self, x: u32, y: u32, tolerance: u8) -> Option<Runs> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let seed = self.pixel(x, y);
        let matches = |x, y| {
            self.pixel(x, y)
                .iter()
                .zip(seed)
                .all(|(a, b)| a.abs_diff(*b) <= tolerance)
        };
        let mut r = Runs {
            left: x,
            right: x,
            top: y,
            bottom: y,
        };
        while r.left > 0 && matches(r.left - 1, y) {
            r.left -= 1;
        }
        while r.right < self.width - 1 && matches(r.right + 1, y) {
            r.right += 1;
        }
        while r.top > 0 && matches(x, r.top - 1) {
            r.top -= 1;
        }
        while r.bottom < self.height - 1 && matches(x, r.bottom + 1) {
            r.bottom += 1;
        }
        Some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_rays_stop_at_first_boundary_not_at_disconnected_matching_pixels() {
        let mut bytes = [0; 8 * 6 * 4];
        for y in 1..5 {
            for x in 2..7 {
                bytes[(y * 8 + x) * 4 + 3] = 255;
            }
        }
        bytes[(2 * 8) * 4 + 3] = 255;
        let s = Surface::from_flattened_pbgra(&bytes, 8, 6).unwrap();
        let r = s.measure(3, 2, 0).unwrap();
        assert_eq!([r.left, r.right, r.top, r.bottom], [2, 6, 1, 4]);
        assert_eq!(r.size(), [5, 4]);
        assert_eq!(s.measure(7, 5, 255).unwrap().size(), [8, 6]);
    }

    #[test]
    fn tolerance_is_inclusive_and_relative_to_the_hovered_output_pixel() {
        let pixels = [[10, 0, 0, 255], [13, 0, 0, 255], [16, 0, 0, 255]].concat();
        let s = Surface::from_flattened_pbgra(&pixels, 3, 1).unwrap();
        assert_eq!(s.measure(0, 0, 3).unwrap().size(), [2, 1]);
        assert_eq!(s.measure(1, 0, 3).unwrap().size(), [3, 1]);
        assert_eq!(s.measure(2, 0, 2).unwrap().size(), [1, 1]);
    }

    #[test]
    fn rejects_truncated_overlong_empty_or_out_of_frame_inputs() {
        for (w, h, len) in [(2, 2, 15), (1, 1, 5), (0, 1, 0), (u32::MAX, u32::MAX, 0)] {
            assert!(Surface::from_flattened_pbgra(&[0; 16][..len], w, h).is_none());
        }
        let s = Surface::from_flattened_pbgra(&[0; 4], 1, 1).unwrap();
        assert!(s.measure(1, 0, 255).is_none());
        assert!(s.measure(0, u32::MAX, 0).is_none());
        assert_eq!(s.measure(0, 0, 0).unwrap().size(), [1, 1]);
    }
}
