//! Checked outer canvas geometry. All offsets are in output pixels; the source
//! remains at its native dimensions even for portrait-to-landscape exports.
use crate::viewport::checked_image_bytes;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub enum Ratio {
    #[default]
    Auto,
    Landscape,
    Classic,
    Square,
    Portrait,
    Custom(std::num::NonZeroU8, std::num::NonZeroU8),
}

impl Ratio {
    fn units(self) -> Option<(u32, u32)> {
        match self {
            Self::Auto => None,
            Self::Landscape => Some((16, 9)),
            Self::Classic => Some((4, 3)),
            Self::Square => Some((1, 1)),
            Self::Portrait => Some((9, 16)),
            Self::Custom(a, b) => {
                let (x, y) = (u32::from(a.get()), u32::from(b.get()));
                let (mut n, mut m) = (x, y);
                while m != 0 {
                    (n, m) = (m, n % m);
                }
                Some((x / n, y / n))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub left: u32,
    pub top: u32,
}

impl Canvas {
    /// `top` points to the first source row, after any optional frame header.
    pub fn fit(source: (u32, u32), padding: u32, header: u32, ratio: Ratio) -> Option<Self> {
        checked_image_bytes(source.0, source.1)?;
        let margins = padding.checked_mul(2)?;
        let card_height = source.1.checked_add(header)?;
        let mut width = source.0.checked_add(margins)?;
        let mut height = card_height.checked_add(margins)?;
        if let Some((x, y)) = ratio.units() {
            let scale = width.div_ceil(x).max(height.div_ceil(y));
            width = scale.checked_mul(x)?;
            height = scale.checked_mul(y)?;
        }
        checked_image_bytes(width, height)?;
        Some(Self {
            width,
            height,
            left: (width - source.0) / 2,
            top: (height - card_height) / 2 + header,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratio_keeps_source_centered_at_native_resolution() {
        for (ratio, x, y) in [
            (Ratio::Landscape, 16, 9),
            (Ratio::Classic, 4, 3),
            (Ratio::Square, 1, 1),
            (Ratio::Portrait, 9, 16),
        ] {
            for source in [(9, 17), (73, 2), (1, 1)] {
                let canvas = Canvas::fit(source, 3, 7, ratio).unwrap();
                assert_eq!(canvas.width * y, canvas.height * x);
                let right = canvas.width - source.0 - canvas.left;
                let bottom = canvas.height - source.1 - canvas.top;
                assert!(canvas.left.abs_diff(right) <= 1 && right >= 3);
                assert!((canvas.top - 7).abs_diff(bottom) <= 1 && bottom >= 3);
            }
        }
        assert_eq!(
            Canvas::fit((11, 9), 3, 4, Ratio::Auto),
            Some(Canvas {
                width: 17,
                height: 19,
                left: 3,
                top: 7,
            })
        );
    }

    #[test]
    fn oversized_canvas_is_rejected_before_allocation() {
        for (size, padding, header) in [
            ((0, 1), 0, 0),
            ((1, 0), 0, 0),
            ((u32::MAX, 1), 0, 0),
            ((1, 1), u32::MAX, 0),
            ((1, 1), 0, u32::MAX),
            ((1, 1), 65536, 0),
        ] {
            assert_eq!(Canvas::fit(size, padding, header, Ratio::Square), None);
        }
    }
}
