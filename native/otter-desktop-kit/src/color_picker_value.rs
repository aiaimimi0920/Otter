//! Pure HSVA/RGBA conversions, HEX/RGB channel formatting, and default palette presets for the unified color picker.
use crate::stroke_style::Color;
use neuro_mini_ui::Rgba;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CodeMode {
    Hex,
    Rgb,
}

impl CodeMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Hex => Self::Rgb,
            Self::Rgb => Self::Hex,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Hex => "HEX ▾",
            Self::Rgb => "RGB ▾",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Hsva {
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub a: f32,
}

impl Hsva {
    pub fn from_rgba(c: Rgba) -> Self {
        let mut out = Self {
            h: 0.0,
            s: 0.0,
            v: 1.0,
            a: c.a as f32 / 255.0,
        };
        out.load_rgb(c.r, c.g, c.b);
        out
    }

    pub fn load_rgb(&mut self, r: u8, g: u8, b: u8) {
        let (rf, gf, bf) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
        let max = rf.max(gf).max(bf);
        let min = rf.min(gf).min(bf);
        let d = max - min;
        if d > 1e-5 {
            self.h = if (max - rf).abs() <= 1e-5 {
                60.0 * (((gf - bf) / d).rem_euclid(6.0))
            } else if (max - gf).abs() <= 1e-5 {
                60.0 * ((bf - rf) / d + 2.0)
            } else {
                60.0 * ((rf - gf) / d + 4.0)
            };
        }
        self.s = if max <= 1e-5 { 0.0 } else { d / max };
        self.v = max;
    }

    pub fn load_rgba(&mut self, c: Rgba, allow_alpha: bool) {
        if c.a == 0 && allow_alpha {
            self.a = 0.0;
        } else {
            self.load_rgb(c.r, c.g, c.b);
            self.a = if allow_alpha { c.a as f32 / 255.0 } else { 1.0 };
        }
    }

    pub fn rgb(self) -> (u8, u8, u8) {
        let h = self.h.rem_euclid(360.0);
        let s = self.s.clamp(0.0, 1.0);
        let v = self.v.clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = v - c;
        let (r, g, b) = if h < 60.0 {
            (c, x, 0.0)
        } else if h < 120.0 {
            (x, c, 0.0)
        } else if h < 180.0 {
            (0.0, c, x)
        } else if h < 240.0 {
            (0.0, x, c)
        } else if h < 300.0 {
            (x, 0.0, c)
        } else {
            (c, 0.0, x)
        };
        (
            ((r + m) * 255.0).round() as u8,
            ((g + m) * 255.0).round() as u8,
            ((b + m) * 255.0).round() as u8,
        )
    }

    pub fn rgba(self, allow_alpha: bool) -> Rgba {
        let (r, g, b) = self.rgb();
        Rgba {
            r,
            g,
            b,
            a: if allow_alpha {
                (self.a.clamp(0.0, 1.0) * 255.0).round() as u8
            } else {
                255
            },
        }
    }

    pub fn hex6(self) -> String {
        let (r, g, b) = self.rgb();
        format!("#{r:02X}{g:02X}{b:02X}")
    }
}

pub(super) fn parse_flexible_hex(raw: &str) -> Option<(u8, u8, u8, Option<u8>)> {
    let s = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match s.len() {
        3 => {
            let d = |i: usize| u8::from_str_radix(&s[i..i + 1], 16).ok().map(|v| v * 17);
            Some((d(0)?, d(1)?, d(2)?, None))
        }
        6 => {
            let v = u32::from_str_radix(s, 16).ok()?;
            Some(((v >> 16) as u8, (v >> 8) as u8, v as u8, None))
        }
        8 => {
            let v = u32::from_str_radix(s, 16).ok()?;
            Some((
                (v >> 24) as u8,
                (v >> 16) as u8,
                (v >> 8) as u8,
                Some(v as u8),
            ))
        }
        _ => None,
    }
}

pub(super) fn default_opaque_palette() -> Vec<Rgba> {
    [
        Color(255, 255, 255),
        Color(0, 0, 0),
        Color(239, 68, 68),
        Color(245, 158, 11),
        Color(234, 179, 8),
        Color(34, 197, 94),
        Color(6, 182, 212),
        Color(59, 130, 246),
        Color(139, 92, 246),
        Color(236, 72, 153),
    ]
    .into_iter()
    .map(|Color(r, g, b)| Rgba::rgb(r, g, b))
    .collect()
}

pub(super) fn same_swatch(a: Rgba, b: Rgba) -> bool {
    (a.a == 0 && b.a == 0) || (a.r == b.r && a.g == b.g && a.b == b.b && a.a == b.a)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hsv_rgb_and_flexible_hex_roundtrip_preserve_channels() {
        for (r, g, b) in [
            (239, 68, 68),
            (34, 197, 94),
            (59, 130, 246),
            (0, 0, 0),
            (255, 255, 255),
        ] {
            let hsv = Hsva::from_rgba(Rgba::rgb(r, g, b));
            assert_eq!(hsv.rgb(), (r, g, b));
        }
        assert_eq!(parse_flexible_hex("#f0a"), Some((255, 0, 170, None)));
        assert_eq!(parse_flexible_hex("102030"), Some((16, 32, 48, None)));
        assert_eq!(
            parse_flexible_hex("#10203080"),
            Some((16, 32, 48, Some(128)))
        );
        assert_eq!(parse_flexible_hex("#12345"), None);
    }
}
