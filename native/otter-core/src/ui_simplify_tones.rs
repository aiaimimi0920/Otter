//! Classify coherent UI ink and resolve palette colours before history replay.
use super::{stage2::RawElement, PixelRect, PlaceholderKind, Rgb, SimplifyPalette};
use crate::translation_color_fit as color;

fn chroma(rgb: Rgb) -> u8 {
    rgb.into_iter().max().unwrap() - rgb.into_iter().min().unwrap()
}

/// Average ink, not the panel behind it. Opposite ClearType fringes cancel;
/// a single coloured icon cannot tint an otherwise neutral label. Limit each
/// run to 64 x 24 samples even for oversized OCR boxes.
pub(super) fn accent(source: &[u8], stride: usize, r: PixelRect, bg: Rgb) -> Option<Rgb> {
    let mut total = 0u32;
    let mut coloured = 0;
    let mut sum = [0u32; 3];
    // Vary the phase across scanlines: a fixed even stride can otherwise
    // sample only one side of every antialiased vertical stem.
    let dx = r.width.div_ceil(64);
    for (row, y) in (r.y..r.bottom()).step_by(r.height.div_ceil(24)).enumerate() {
        for x in (r.x + row % dx..r.right()).step_by(dx) {
            let rgb = color::read(source, stride, x, y);
            if color::ink_distance(rgb, bg) < 290 {
                continue;
            }
            total += 1;
            if chroma(rgb) >= 64 {
                coloured += 1;
                for i in 0..3 {
                    sum[i] += u32::from(rgb[i]);
                }
            }
        }
    }
    if coloured < 6 || coloured * 5 < total * 3 {
        return None;
    }
    let mean = sum.map(|v| (v / coloured) as u8);
    (chroma(mean) >= 80 && color::ink_distance(mean, bg) >= 290).then_some(mean)
}

pub(super) fn same_ink(a: Option<Rgb>, b: Option<Rgb>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => color::ink_distance(a, b) < 350,
        (None, None) => true,
        _ => false,
    }
}

// OCR may return a single box for a neutral label and a trailing link.
// Recover a single colour boundary only across a genuine paper gutter.
// Recheck both runs with the same fringe-resistant sampler as other labels.
pub(super) fn trailing_link(
    source: &[u8],
    stride: usize,
    el: &mut RawElement,
    bg: Rgb,
) -> Option<RawElement> {
    let r = el.rect;
    let h = r.height;
    if !(12..=36).contains(&h) || r.width < h * 5 || r.width > 1024 || chroma(bg) > 24 {
        return None;
    }
    let mut start = r.right();
    for x in (r.x..r.right()).rev() {
        let mut neutral = false;
        let mut coloured = false;
        for y in r.y..r.bottom() {
            let p = color::read(source, stride, x, y);
            if color::ink_distance(p, bg) < 290 {
                continue;
            }
            neutral |= chroma(p) < 36;
            coloured |= chroma(p) >= 80;
        }
        if coloured {
            start = x;
        }
        if !neutral {
            continue;
        }
        if x + 4 > start || r.right() - start < 2 * h || x + 1 - r.x < 2 * h {
            return None;
        }
        let link = PixelRect {
            x: start,
            width: r.right() - start,
            ..r
        };
        let prefix = PixelRect {
            width: x + 1 - r.x,
            ..r
        };
        let ink = accent(source, stride, link, bg)?;
        if accent(source, stride, prefix, bg).is_some() {
            return None;
        }
        el.rect = prefix;
        el.dominant_rgb = None;
        return Some(RawElement {
            rect: link,
            kind: el.kind,
            dominant_rgb: Some(ink),
        });
    }
    None
}

pub(super) fn resolve(
    el: &RawElement,
    bg: Rgb,
    palette: SimplifyPalette,
    backdrop: bool,
    source: &[u8],
    stride: usize,
) -> Rgb {
    use PlaceholderKind::*;
    let neutral = choose_fill(bg, el.kind, el.dominant_rgb, palette);
    if palette != SimplifyPalette::Auto {
        return neutral;
    }
    // Keep status dots but never carry the colours of avatar photos through.
    let weight = match el.kind {
        TitleBar => 150,
        BodyBar => 114,
        Circle if el.rect.width.max(el.rect.height) <= 16 => 168,
        Circle if el.rect.width.max(el.rect.height) <= 28 => 108,
        _ => 0,
    };
    let fill = match el.dominant_rgb {
        Some(c) if weight > 0 && chroma(c) >= 64 => color::mix(bg, c, weight),
        // A neutral badge can have a coloured leading icon. Tint the entire
        // face very lightly rather than preserving a separate miniature glyph.
        Some(c)
            if el.kind == RoundedPill && chroma(c) < 24 && el.rect.width >= 2 * el.rect.height =>
        {
            let icon = PixelRect {
                width: el.rect.height,
                ..el.rect
            };
            let base = if el.rect.height >= 36 && color::ink_distance(bg, c) >= 700 {
                color::mix(neutral, c, 30)
            } else {
                neutral
            };
            accent(source, stride, icon, c).map_or(base, |ink| color::mix(base, ink, 44))
        }
        _ => neutral,
    };
    // Only mute the simplified objects. Keep the original paper, structural
    // rules and the highlighted pixels intact, including on dark screenshots.
    if backdrop {
        color::mix(
            fill,
            bg,
            if el.kind == RoundedPill && chroma(fill) > 48 {
                68
            } else {
                32
            },
        )
    } else {
        fill
    }
}

fn choose_fill(
    bg: Rgb,
    kind: PlaceholderKind,
    dominant: Option<Rgb>,
    palette: SimplifyPalette,
) -> Rgb {
    let lum = color::lightness(bg);
    let dark_bg = lum < 128;

    // Preserve muted desaturated hue of accent buttons/pills in Auto & Accent modes.
    if kind == PlaceholderKind::RoundedPill
        && matches!(palette, SimplifyPalette::Auto | SimplifyPalette::Accent)
    {
        if let Some(dom) = dominant {
            let sat = dom.into_iter().max().unwrap() - dom.into_iter().min().unwrap();
            if sat >= 28 {
                let muted = color::mix(dom, bg, 112);
                return muted;
            }
        }
    }

    match palette {
        SimplifyPalette::Auto => match (dark_bg, kind) {
            (true, PlaceholderKind::TitleBar) => color::mix(bg, [226, 232, 240], 96),
            (true, PlaceholderKind::RoundedPill) => color::mix(bg, [148, 163, 184], 88),
            (true, _) => color::mix(bg, [186, 198, 214], 68),
            (false, PlaceholderKind::TitleBar) => color::mix(bg, [80, 108, 145], 92),
            (false, PlaceholderKind::RoundedPill) => color::mix(bg, [120, 148, 182], 66),
            (false, PlaceholderKind::Circle) => color::mix(bg, [100, 128, 163], 80),
            (false, _) => color::mix(bg, [110, 132, 164], 65),
        },
        SimplifyPalette::Light => match kind {
            PlaceholderKind::TitleBar => [186, 193, 204],
            PlaceholderKind::RoundedPill => [170, 179, 192],
            _ => [206, 212, 222],
        },
        SimplifyPalette::Dark => match kind {
            PlaceholderKind::TitleBar => [92, 102, 118],
            PlaceholderKind::RoundedPill => [78, 88, 104],
            _ => [66, 75, 89],
        },
        SimplifyPalette::Accent => match (dark_bg, kind) {
            (true, PlaceholderKind::TitleBar) => [178, 204, 88],
            (false, PlaceholderKind::TitleBar) => [118, 142, 52],
            (true, _) => color::mix(bg, [196, 218, 110], 72),
            (false, _) => color::mix(bg, [132, 152, 74], 56),
        },
    }
}
