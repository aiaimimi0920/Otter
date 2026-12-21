//! Decorative chrome has fixed geometry and no API for window titles or other metadata.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize)]
pub(in crate::desktop) enum Header {
    #[default]
    None,
    Mac,
    Windows,
}
otter_core::impl_json_enum! {
    for Header {
        "None" => None,
        "Mac" => Mac,
        "Windows" => Windows,
    }
}

impl Header {
    pub(in crate::desktop) fn height(self) -> u32 {
        match self {
            Self::None => 0,
            _ => 24,
        }
    }

    #[cfg(test)]
    pub(in crate::desktop) fn next(self) -> Self {
        match self {
            Self::None => Self::Mac,
            Self::Mac => Self::Windows,
            Self::Windows => Self::None,
        }
    }

    /// Sample in card-local coordinates so a ratio change only translates the bar.
    fn sample(self, width: u32, x: f32, y: f32) -> [u8; 3] {
        let neutral = [232, 232, 232];
        let right = width as f32 - x;
        match self {
            Self::Mac => {
                for (cx, color) in [
                    (12., [95, 95, 255]),
                    (26., [46, 189, 255]),
                    (40., [76, 200, 40]),
                ] {
                    if cx + 5. <= width as f32 && (x - cx).powi(2) + (y - 12.).powi(2) <= 20.25 {
                        return color;
                    }
                }
                neutral
            }
            Self::Windows => {
                let glyph = [61; 3];
                let centered = (right - 12.).abs();
                let dy = (y - 12.).abs();
                if width >= 24 && centered.max(dy) <= 4. && (centered - dy).abs() <= 0.8 {
                    return glyph;
                }
                let edge = (right - 32.).abs().max(dy);
                if width >= 44 && (3.0..=4.25).contains(&edge) {
                    return glyph;
                }
                if width >= 64 && (48.0..=56.0).contains(&right) && dy < 0.75 {
                    return glyph;
                }
                neutral
            }
            Self::None => neutral,
        }
    }

    pub(super) fn pixel(self, width: u32, x: u32, y: u32) -> [u8; 3] {
        let mut sum = [0u32; 3];
        for sy in 0..4 {
            for sx in 0..4 {
                let color = self.sample(
                    width,
                    x as f32 + (sx as f32 + 0.5) / 4.,
                    y as f32 + (sy as f32 + 0.5) / 4.,
                );
                for (value, c) in sum.iter_mut().zip(color) {
                    *value += u32::from(c);
                }
            }
        }
        sum.map(|c| ((c + 8) / 16) as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glyphs_are_bounded_and_small_cards_do_not_get_partial_controls() {
        for header in [Header::Mac, Header::Windows] {
            assert_eq!(header.height(), 24);
            for y in 0..24 {
                for x in 0..8 {
                    assert_eq!(header.pixel(8, x, y), [232; 3]);
                }
            }
        }
        assert_eq!(Header::None.height(), 0);
        assert_eq!(Header::Mac.pixel(100, 12, 12), [95, 95, 255]);
        assert_eq!(Header::Mac.pixel(100, 26, 12), [46, 189, 255]);
        assert_eq!(Header::Mac.pixel(100, 40, 12), [76, 200, 40]);
        assert_ne!(Header::Windows.pixel(100, 88, 12), [232; 3]);
        assert_eq!(Header::Windows.pixel(100, 10, 12), [232; 3]);
    }
}
