//! Match a single segmented math glyph to local fonts. Cache only the references, never user pixels.
use std::sync::OnceLock;
use windows::{
    core::{w, PCWSTR},
    Win32::Graphics::{
        DirectWrite::{DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED},
        Gdi::*,
    },
};

const SIDE: usize = 16;
const MAX_EDGE: usize = 192;
const DIGITS: &str = "0123456789";
const LATIN: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
const GREEK: &str = "αβγδεζηθλμνξπρστφχωΓΔΘΛΣΦΩ";
const OPERATORS: &str = "+-−=≠±×÷/()[]{}<>≤≥∞∫∑∏∂∇√";
const MATH_STYLES: [char; 2] = ['𝑎', '𝒂'];

// Count distinct strokes crossing the rows and columns in four bands per
// axis. Multiple coverage levels tolerate antialiased seams in small type.
// This separates closed loops from bars (0 vs θ) and curled x from z.
fn crossings(ink: &[u8; SIDE * SIDE]) -> [u8; 8] {
    let peak = u16::from(ink.iter().copied().max().unwrap_or_default());
    let mut counts = [0; 8];
    for level in [35, 50, 65] {
        let on = |i: usize| u16::from(ink[i]) * 100 >= level * peak;
        for i in 0..ink.len() {
            if on(i) {
                let (x, y) = (i % SIDE, i / SIDE);
                counts[x * 4 / SIDE] += u8::from(y == 0 || !on(i - SIDE));
                counts[4 + y * 4 / SIDE] += u8::from(x == 0 || !on(i - 1));
            }
        }
    }
    counts
}

struct Shape {
    aspect: f32,
    ink: [u8; SIDE * SIDE],
    norm: f32,
    crossings: [u8; 8],
}

impl Shape {
    fn from_mask(mask: &[u8], width: usize, height: usize) -> Option<Self> {
        if !(1..=MAX_EDGE).contains(&width)
            || !(1..=MAX_EDGE).contains(&height)
            || mask.len() != width * height
        {
            return None;
        }
        let peak = *mask.iter().max()?;
        if peak < 64 {
            return None;
        }
        let threshold = (u16::from(peak) * 45 / 100) as u8;
        let (mut x0, mut y0, mut x1, mut y1) = (width, height, 0, 0);
        let mut filled = 0;
        for (i, v) in mask.iter().enumerate() {
            if *v >= threshold {
                filled += 1;
                let (x, y) = (i % width, i / width);
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
        let (w, h) = (x1 - x0, y1 - y0);
        // Downsampling several touching characters can make a sparse, wide
        // crop look like a minus. A real horizontal bar is close to solid.
        let bar = w >= 5 && w >= 4 * h;
        if w < 2
            || (bar && filled * 10 < w * h * 7)
            || (!bar && (h < 4 || filled * 10 >= w * h * 9))
        {
            return None;
        }
        // Integrate area rather than sample points: signs and superscripts often have one-pixel strokes.
        let mut area = [0u32; SIDE * SIDE];
        for y in 0..h {
            for x in 0..w {
                let value = mask[(y0 + y) * width + x0 + x] as u32;
                if value == 0 {
                    continue;
                }
                let (l, t) = (x * SIDE, y * SIDE);
                for v in t / h..=(t + SIDE - 1) / h {
                    let dy = (t + SIDE).min((v + 1) * h) - t.max(v * h);
                    for u in l / w..=(l + SIDE - 1) / w {
                        let dx = (l + SIDE).min((u + 1) * w) - l.max(u * w);
                        area[v * SIDE + u] += value * (dx * dy) as u32;
                    }
                }
            }
        }
        let ink = area.map(|v| (v / (w * h) as u32) as u8);
        let norm = (ink.iter().map(|&v| u32::from(v).pow(2)).sum::<u32>() as f32).sqrt();
        if norm == 0.0 {
            return None;
        }
        Some(Self {
            aspect: (w as f32 / h as f32).ln(),
            ink,
            norm,
            crossings: crossings(&ink),
        })
    }

    fn similarity(&self, other: &Self) -> f32 {
        // Cosine similarity tolerates different contrast. Penalize deformation
        // from stretching to the square grid before comparing the ink.
        let aspect = (self.aspect - other.aspect).abs();
        if aspect > 0.45 {
            return 0.;
        }
        let dot = self
            .ink
            .iter()
            .zip(&other.ink)
            .map(|(&a, &b)| u32::from(a) * u32::from(b))
            .sum::<u32>();
        let shape = dot as f32 / (self.norm * other.norm) - aspect * 0.18;
        let difference = self
            .crossings
            .iter()
            .zip(&other.crossings)
            .map(|(&a, &b)| u16::from(a.abs_diff(b)))
            .sum::<u16>();
        // Each axis contributes SIDE samples at each of three levels.
        let strokes = 1. - f32::from(difference) / (2 * 3 * SIDE * 2) as f32;
        shape * 0.8 + strokes * 0.2
    }
}

fn raster(dc: HDC, index: u16) -> Option<Shape> {
    let one = FIXED { fract: 0, value: 1 };
    let identity = MAT2 {
        eM11: one,
        eM22: one,
        ..Default::default()
    };
    let mut metrics = GLYPHMETRICS::default();
    let mut bitmap = [0u8; 64 * 64];
    // The selected font and DC remain alive for this call; GDI is given the
    // actual byte capacity, not a size derived from the returned metrics.
    let len = unsafe {
        GetGlyphOutlineW(
            dc,
            index.into(),
            GET_GLYPH_OUTLINE_FORMAT(GGO_GRAY8_BITMAP.0 | GGO_GLYPH_INDEX.0),
            &mut metrics,
            bitmap.len() as u32,
            Some(bitmap.as_mut_ptr().cast()),
            &identity,
        )
    } as usize;
    let (w, h) = (metrics.gmBlackBoxX as usize, metrics.gmBlackBoxY as usize);
    if len > bitmap.len() || w == 0 || h == 0 || w > 64 || h > 64 {
        return None;
    }
    let stride = (w + 3) & !3;
    if len < stride * h {
        return None;
    }
    // GGO_GRAY8_BITMAP is DWORD aligned, with 0..64, not 0..255, coverage.
    for y in 0..h {
        for x in 0..w {
            bitmap[y * w + x] = bitmap[y * stride + x].saturating_mul(4);
        }
    }
    Shape::from_mask(&bitmap[..w * h], w, h)
}

// A math font has separate italic alphabets outside the BMP. Asking GDI for
// italic ASCII merely shears ordinary letters. Resolve the Unicode math glyph
// indices on this exact selected face, then rasterize normally with GDI.
fn math_italic(dc: HDC, all: &mut Vec<(char, Shape)>) -> windows::core::Result<()> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let face = unsafe { factory.GetGdiInterop()?.CreateFontFaceFromHdc(dc)? };
    for start in MATH_STYLES {
        let mut codes: [u32; 26] = std::array::from_fn(|i| start as u32 + i as u32);
        // The regular italic h was already encoded in Letterlike Symbols.
        if start == '𝑎' {
            codes[7] = 'ℎ' as u32;
        }
        let mut indices = [0; 26];
        unsafe { face.GetGlyphIndices(codes.as_ptr(), codes.len() as u32, indices.as_mut_ptr())? };
        collect(dc, 'a'..='z', &indices, all);
    }
    Ok(())
}

fn collect(
    dc: HDC,
    labels: impl Iterator<Item = char>,
    indices: &[u16],
    all: &mut Vec<(char, Shape)>,
) {
    for (ch, &index) in labels.zip(indices) {
        if index == 0 || index == u16::MAX {
            continue;
        }
        if let Some(shape) = raster(dc, index) {
            all.push((if ch == '−' { '-' } else { ch }, shape));
        }
    }
}

fn templates() -> Vec<(char, Shape)> {
    let alphabet = [DIGITS, LATIN, GREEK, OPERATORS].concat();
    let faces = [
        (w!("Cambria Math"), 0, 19, alphabet.as_str(), true),
        (w!("Cambria Math"), 0, 28, alphabet.as_str(), false),
        (w!("Times New Roman"), 1, 21, alphabet.as_str(), false),
        (w!("Segoe UI"), 0, 19, alphabet.as_str(), false),
        (w!("Segoe UI"), 0, 28, alphabet.as_str(), false),
        (w!("Cambria Math"), 0, 13, DIGITS, true),
        // Small powers and upright delimiters are hinted differently from
        // body text. Restrict the extra comparisons to those glyph classes.
        (w!("Cambria Math"), 0, 11, DIGITS, false),
        (w!("Times New Roman"), 0, 21, "0123456789≠", false),
        (w!("Segoe UI"), 0, 18, "()", false),
        (w!("Cambria Math"), 1, 16, GREEK, false),
        (w!("Georgia"), 0, 13, OPERATORS, false),
        (w!("Segoe UI"), 0, 13, DIGITS, false),
    ];
    let count = faces
        .iter()
        .map(|(_, _, _, chars, math)| {
            chars.chars().count() + if *math { 26 * MATH_STYLES.len() } else { 0 }
        })
        .sum();
    let mut all = Vec::with_capacity(count);
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return all;
    }
    // Only this thread touches these handles. Always restore the previous
    // font before deletion, including on failure to resolve glyph indices.
    for (face, italic, em, chars, math) in faces {
        // BMP characters here: exactly one UTF-16 code unit per glyph index.
        let text: Vec<u16> = chars.encode_utf16().collect();
        let mut indices = vec![0u16; text.len()];
        unsafe {
            let font = CreateFontW(
                -em,
                0,
                0,
                0,
                400,
                italic,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                ANTIALIASED_QUALITY,
                0,
                face,
            );
            if font.is_invalid() {
                continue;
            }
            let previous = SelectObject(dc, font.into());
            if !previous.is_invalid() {
                let n = GetGlyphIndicesW(
                    dc,
                    PCWSTR(text.as_ptr()),
                    text.len() as i32,
                    indices.as_mut_ptr(),
                    GGI_MARK_NONEXISTING_GLYPHS,
                );
                if n as usize == text.len() {
                    collect(dc, chars.chars(), &indices, &mut all);
                }
                if math {
                    // DirectWrite is an enhancement; keep all available BMP
                    // references if the selected face cannot provide it.
                    let _ = math_italic(dc, &mut all);
                }
                let _ = SelectObject(dc, previous);
            }
            let _ = DeleteObject(font.into());
        }
    }
    unsafe {
        let _ = DeleteDC(dc);
    }
    all
}

pub(super) fn classify(mask: &[u8], width: usize, height: usize) -> Option<char> {
    static TEMPLATES: OnceLock<Vec<(char, Shape)>> = OnceLock::new();
    let target = Shape::from_mask(mask, width, height)?;
    let (mut best, mut next) = ((' ', 0.0), (' ', 0.0));
    for (ch, reference) in TEMPLATES.get_or_init(templates) {
        let score = target.similarity(reference);
        if score > best.1 {
            if *ch != best.0 {
                next = best;
            }
            best = (*ch, score);
        } else if score > next.1 && *ch != best.0 {
            next = (*ch, score);
        }
    }
    let margin = best.1 - next.1;
    // Tight crops lose the baseline. For visually tied case variants prefer
    // lowercase variables, and prefer a digit in a zero/O tie.
    if best.1 >= 0.89 && margin <= 0.02 {
        if best.0.eq_ignore_ascii_case(&next.0) {
            return Some(best.0.to_ascii_lowercase());
        }
        if matches!((best.0, next.0), ('0', 'O' | 'o') | ('O' | 'o', '0')) {
            return Some('0');
        }
    }
    // Require a lead over a *different* character, not another rendering of
    // the same character at a different size.
    // A radical without its overbar loses coverage on the thin diagonal
    // at small sizes. Require a decisive lead over other glyphs.
    let radical = best.0 == '√' && best.1 >= 0.79 && margin > 0.2;
    (radical || best.1 >= 0.81 && margin > 0.012).then_some(best.0)
}

#[cfg(test)]
mod tests {
    use super::classify;

    #[test]
    fn local_ocr_math_glyph_distinguishes_zero_and_theta() {
        // Hold the outline fixed and vary the width of the ring. A middle
        // stroke should change the reading even at a small raster size.
        for inner in [0.3, 0.6] {
            let mut pixels: [u8; 8 * 16] = std::array::from_fn(|i| {
                let x = (i % 8) as f32 / 4.0 - 3.5 / 4.0;
                let y = (i / 8) as f32 / 8.0 - 7.5 / 8.0;
                255 * u8::from((inner..=1.0).contains(&(x * x + y * y)))
            });
            assert_eq!(classify(&pixels, 8, 16), Some('0'), "inner {inner}");
            pixels[7 * 8..9 * 8].fill(240);
            assert_eq!(classify(&pixels, 8, 16), Some('θ'), "inner {inner}");
        }
    }

    #[test]
    fn local_ocr_math_glyph_tolerates_ink_padding_and_stroke_scale() {
        // Synthetic masks, deliberately independent of the GDI templates.
        let plus = concat!(
            ".....#..... .....#..... .....#..... .....#..... .....#..... ",
            "########### ",
            ".....#..... .....#..... .....#..... .....#..... .....#.....",
        );
        let pi = concat!(
            ".########### ############ #.##....##.. ..##....##.. ",
            "..##....##.. ..##....##.. ..##....##.. ..##....##.. ",
            "..##....##.. ..##....###. .###.....###",
        );
        for (ch, rows) in [
            ('+', plus),
            ('=', "########### ........... ........... ###########"),
            ('a', ".####. #...## ....## .##### ##..## ##..## .###.#"),
            ('π', pi),
        ] {
            let w = rows.split_whitespace().next().unwrap().len();
            let h = rows.split_whitespace().count();
            for scale in [1, 2] {
                let (width, height) = (w * scale + 2, h * scale + 2);
                let mut pixels = vec![0; width * height];
                for (y, row) in rows.split_whitespace().enumerate() {
                    for (x, ink) in row.bytes().enumerate() {
                        if ink == b'#' {
                            for i in 0..scale {
                                let start = (y * scale + i + 1) * width + x * scale + 1;
                                pixels[start..start + scale].fill(160);
                            }
                        }
                    }
                }
                assert_eq!(
                    classify(&pixels, width, height),
                    Some(ch),
                    "{ch} scale {scale}"
                );
            }
        }
    }

    #[test]
    fn local_ocr_math_glyph_rejects_invalid_ambiguous_and_noise_masks() {
        let noise: [u8; 121] = std::array::from_fn(|i| if i % 2 == 0 { 255 } else { 0 });
        let streaks: [u8; 1440] = std::array::from_fn(|i| if i % 3 == 1 { 0 } else { 255 });
        for (case, mask, w, h) in [
            ("empty", &[][..], 0, 0),
            ("overflow", &[1], usize::MAX, 2),
            ("truncated", &[255; 8], 9, 1),
            ("too wide", &[255; 193], 193, 1),
            ("no contrast", &[0; 64], 8, 8),
            ("solid block", &[255; 72], 4, 18),
            ("checkerboard", &noise, 11, 11),
            ("not a minus", &streaks, 120, 12),
        ] {
            assert_eq!(classify(mask, w, h), None, "{case}");
        }
    }
}
