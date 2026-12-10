//! Print pixels are opaque sRGB on white paper; no reversible layer is involved.
use crate::wcag_contrast::linear_srgb;

pub fn paper_rgb([b, g, r, a]: [u8; 4]) -> [u8; 3] {
    [r, g, b].map(|c| c.saturating_add(255 - a))
}

pub fn detect_dark_dominant(pbgra: &[u8], width: u32, height: u32) -> bool {
    if crate::viewport::checked_image_bytes(width, height) != Some(pbgra.len()) {
        return false;
    }
    let transform = InkSaver::new();
    let (mut sum, mut dark, mut count) = (0., 0, 0);
    let w = width as usize;
    for row in pbgra
        .chunks_exact(w * 4)
        .step_by((height as usize).div_ceil(128))
    {
        for px in row.chunks_exact(4).step_by(w.div_ceil(128)) {
            let rgb = paper_rgb(px.try_into().unwrap());
            let [r, g, b] = rgb.map(|v| transform.linear[v as usize]);
            sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            dark += usize::from(to_lab([r, g, b])[0] < 0.25);
            count += 1;
        }
    }
    sum < 0.34 * count as f32 && dark * 100 >= count * 55
}

pub struct InkSaver {
    linear: [f32; 256],
    // Exact RGB-keyed direct-mapped cache, bounded independently of image size.
    colors: [([u8; 3], [u8; 3]); 2048],
    used: [bool; 2048],
}

impl InkSaver {
    pub fn new() -> Self {
        Self {
            linear: std::array::from_fn(|i| linear_srgb(i as u8) as f32),
            colors: [([0; 3], [0; 3]); 2048],
            used: [false; 2048],
        }
    }

    pub fn paper(&mut self, pixel: [u8; 4], save: bool) -> [u8; 4] {
        if pixel[3] == 0 {
            return [255; 4];
        }
        let mut rgb = paper_rgb(pixel);
        if save {
            let key = u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
            let i = (key.wrapping_mul(2654435761) >> 21) as usize;
            if !self.used[i] || self.colors[i].0 != rgb {
                self.used[i] = true;
                self.colors[i] = (rgb, self.transform(rgb));
            }
            rgb = self.colors[i].1;
        }
        let [r, g, b] = rgb;
        [b, g, r, 255]
    }

    fn transform(&self, rgb: [u8; 3]) -> [u8; 3] {
        let [l, a, b] = to_lab(rgb.map(|v| self.linear[v as usize]));
        let chroma2 = a * a + b * b;
        let linear = if chroma2 < 0.035 * 0.035 || (l < 0.25 && chroma2 < 0.055 * 0.055) {
            // Snap near-neutral backgrounds to actual paper white instead of light gray ink.
            if l < 0.25 {
                return [255; 3];
            }
            let neutral = (1.03 - 1.06 * l).clamp(0., 1.).powi(3);
            [neutral; 3]
        } else {
            let l = (0.92 - 0.65 * l).clamp(0.28, 0.62);
            // Reduce both chroma coordinates together to fit the gamut without rotating hue.
            let inside = |p: [f32; 3]| p.iter().all(|x| (0. ..=1.).contains(x));
            let rgb = from_lab(l, a, b);
            if inside(rgb) {
                rgb
            } else {
                let (mut low, mut high) = (0., 1.);
                for _ in 0..10 {
                    let c = (low + high) * 0.5;
                    if inside(from_lab(l, a * c, b * c)) {
                        low = c;
                    } else {
                        high = c;
                    }
                }
                from_lab(l, a * low, b * low)
            }
        };
        linear.map(|v| {
            let i = self.linear.partition_point(|&x| x < v).clamp(1, 255);
            if v - self.linear[i - 1] <= self.linear[i] - v {
                (i - 1) as u8
            } else {
                i as u8
            }
        })
    }
}

fn to_lab([r, g, b]: [f32; 3]) -> [f32; 3] {
    let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
    let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
    let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
    [
        0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
        1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
        0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
    ]
}

fn from_lab(l: f32, a: f32, b: f32) -> [f32; 3] {
    let lms_l = (l + 0.39633778 * a + 0.21580376 * b).powi(3);
    let lms_m = (l - 0.105561346 * a - 0.06385417 * b).powi(3);
    let lms_s = (l - 0.08948418 * a - 1.2914855 * b).powi(3);
    [
        4.0767417 * lms_l - 3.3077116 * lms_m + 0.23096994 * lms_s,
        -1.268438 * lms_l + 2.6097574 * lms_m - 0.3413194 * lms_s,
        -0.0041960863 * lms_l - 0.7034186 * lms_m + 1.7076147 * lms_s,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deep_background_prints_white_but_red_annotation_preserves_hue() {
        let background = [0x2a, 0x17, 0x0f, 255];
        let foreground = [0xfc, 0xfa, 0xf8, 255];
        let annotation = [0x5e, 0x3f, 0xf4, 255];
        let mut source = [background; 100];
        source[..5].fill(foreground);
        source[5..10].fill(annotation);
        assert!(detect_dark_dominant(source.as_flattened(), 10, 10));
        assert!(!detect_dark_dominant(
            [foreground; 100].as_flattened(),
            10,
            10
        ));
        let mut transform = InkSaver::new();
        assert_eq!(transform.paper(background, true), [255; 4]);
        assert!(transform.paper(foreground, true)[0] <= 10);
        let [b, g, r, _] = transform.paper(annotation, true);
        assert!(i32::from(r) - i32::from(g) >= 85 && r > b && b > g);
        assert_eq!(
            transform.paper([12, 24, 36, 64], false),
            [203, 215, 227, 255]
        );
        assert_eq!(transform.paper([0; 4], true), [255; 4]);
    }
}
