//! Repair damaged, printed math in the transient selection scene only. Never
//! use a guessed identity or fill in a missing term: every mark must have ink,
//! and the result must agree with the legible part of the system transcript.
use super::{Area, Kind, OcrDocument, Run};

#[path = "local_ocr_math_fraction.rs"]
mod fraction;
#[path = "local_ocr_math_glyph.rs"]
mod glyph;
#[path = "local_ocr_math_line.rs"]
mod line;
#[path = "local_ocr_math_parts.rs"]
mod parts;

struct Mask {
    data: Vec<u8>,
    w: usize,
    h: usize,
}

impl Mask {
    fn read(pixels: &[u8], stride: usize, area: Area, budget: &mut usize) -> Option<Self> {
        let height = pixels.len().checked_div(stride.checked_mul(4)?)?;
        let x = (area.l as usize).saturating_sub(1);
        let y = (area.t as usize).saturating_sub(1);
        let w = (area.r.ceil() as usize)
            .saturating_add(1)
            .min(stride)
            .checked_sub(x)?;
        let h = (area.b.ceil() as usize)
            .saturating_add(1)
            .min(height)
            .checked_sub(y)?;
        if !(6..=1024).contains(&w) || !(7..=160).contains(&h) || w * h > 65536 {
            return None;
        }
        *budget = budget.checked_sub(w * h)?;
        // Use the modal paper level, not the mean of the (possibly very
        // tightly cropped) glyphs. Both light/dark and colored ink work.
        let mut levels = [0u32; 766];
        let mut samples = Vec::with_capacity(w * h);
        for j in y..y + h {
            let start = (j * stride + x) * 4;
            for p in pixels[start..start + w * 4].chunks_exact(4) {
                if p[3] != 255 {
                    return None;
                }
                let v = u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2]);
                levels[v as usize] += 1;
                samples.push(v);
            }
        }
        let (paper, &count) = levels.iter().enumerate().max_by_key(|(_, v)| *v)?;
        if (count as usize) * 3 < w * h {
            return None;
        }
        let diff = |v: u16| u32::from(v.abs_diff(paper as u16));
        let peak = samples.iter().copied().map(diff).max()?;
        if peak < 150 {
            return None;
        }
        let data = samples
            .into_iter()
            .map(|v| (diff(v) * 255 / peak) as u8)
            .collect();
        Some(Self { data, w, h })
    }

    fn region(&self, [l, t, r, b]: [usize; 4]) -> Self {
        let mut data = Vec::with_capacity((r - l) * (b - t));
        for y in t..b {
            data.extend_from_slice(&self.data[y * self.w + l..y * self.w + r]);
        }
        Self {
            data,
            w: r - l,
            h: b - t,
        }
    }

    fn ink(&self, x: usize, y: usize) -> bool {
        self.data[y * self.w + x] >= 120
    }
}

// Both the native-word and independent pixel paths share this per-pin limit.
pub(super) struct Budget {
    pixels: usize,
    glyphs: usize,
}

impl Budget {
    pub(super) fn new() -> Self {
        Self {
            pixels: 262144,
            glyphs: 384,
        }
    }

    pub(super) fn equation(&mut self, pixels: &[u8], width: u32, area: Area) -> Option<String> {
        let mask = Mask::read(pixels, width as usize, area, &mut self.pixels)?;
        let text = mask
            .display(&mut self.glyphs)
            .or_else(|| mask.line(&mut self.glyphs))?;
        let (left, right) = text.split_once(['=', '≠', '≥', '≤'])?;
        // Standalone recovery may have no WinRT anchor at all. Require two
        // operands separated by a relation, never just a rule or a number.
        (left.contains(char::is_alphanumeric)
            && right.contains(char::is_alphanumeric)
            && text.len() <= 1024
            && !text.ends_with('='))
        .then_some(text)
    }
}

pub(super) fn agrees(old: &str, new: &str, display: bool) -> bool {
    // Repeated Latin letters and digits are evidence too. Do not accept a
    // clipped crop that lost one. Stacked OCR fragments may be out of order.
    let mut observed = new
        .replace(r"\frac", "")
        .chars()
        .filter_map(|c| match c {
            '⁰' => Some('0'),
            '¹' => Some('1'),
            '²' => Some('2'),
            '³' => Some('3'),
            '⁴'..='⁹' => char::from_u32('4' as u32 + (c as u32 - '⁴' as u32)),
            _ if c.is_ascii_alphanumeric() || c == 'Δ' => Some(c),
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut matched = 0;
    let mut broken_rule = display && new.contains(r"\frac{");
    for (offset, c) in old
        .char_indices()
        .filter(|(_, c)| c.is_ascii_alphanumeric())
    {
        // A slanted math x may be read as an open c, and an outlined delta
        // as A. These are allowed alignments only after optical recognition;
        // no substitutions are made in either transcript.
        let Some(index) = observed
            .iter()
            .position(|&v| v == c || matches!((c, v), ('c', 'x') | ('A', 'Δ')))
        else {
            // A single fraction bar can be read as underscores surrounding
            // a spurious letter. Keep every digit and require two other
            // anchors even when both tiers were optically verified.
            if broken_rule
                && c.is_ascii_alphabetic()
                && old[..offset].ends_with('_')
                && old[offset + 1..].starts_with('_')
            {
                broken_rule = false;
                continue;
            }
            return false;
        };
        if display {
            observed.swap_remove(index);
        } else {
            observed.drain(..=index);
        }
        matched += 1;
    }
    matched >= 2 && new.len() <= 1024 && (display || new.contains(['=', '≠', '≥', '≤', '±']))
}

pub(super) fn refine(doc: &OcrDocument, pixels: &[u8], runs: &mut [Run], budget: &mut Budget) {
    for run in runs.iter_mut().filter(|r| r.formula()) {
        let display = run.kind == Kind::Display;
        let old = &run.text;
        if old.len() > 1024 || old.contains(['\\', '$']) {
            continue;
        }
        let suspect = old.contains(['：', '（', '）', '^', '_'])
            || old.chars().any(|c| matches!(c, '\u{4e00}'..='\u{9fff}'))
            || old
                .as_bytes()
                .windows(2)
                .any(|s| s[0].is_ascii_alphabetic() && s[1].is_ascii_digit());
        if !display && !suspect {
            continue;
        }
        let Some(mask) = Mask::read(
            pixels,
            doc.source_width as usize,
            run.area,
            &mut budget.pixels,
        ) else {
            continue;
        };
        let corrected = if display {
            mask.display(&mut budget.glyphs)
        } else {
            mask.line(&mut budget.glyphs)
        };
        if let Some(text) = corrected.filter(|s| agrees(old, s, display)) {
            run.text = text;
        }
        if budget.glyphs == 0 {
            break;
        }
    }
}

#[cfg(test)]
#[test]
fn local_ocr_math_requires_original_evidence_and_bounded_opaque_pixels() {
    assert!(agrees("x2 + x：0", "x² + x = 0", false));
    assert!(!agrees("x2 + x：0", "x² = 0", false));
    assert!(!agrees("x2 + x：0", "x² + y = 0", false));
    assert!(!agrees("?", "x² + x = 0", true));
    let fraction = r"y = \frac{1}{2} / 3";
    assert!(agrees("_ _g_ /23", fraction, true));
    for bad in [
        "_g_ /3",
        "_g_ /24",
        "_7_ /23",
        "g /23",
        "_go_ /23",
        "_g_ _b_ /23",
    ] {
        assert!(!agrees(bad, fraction, true), "{bad}");
    }
    assert!(!agrees("_g_ /23", "y = 12 / 3", false));
    let rect = Area::new(0., 0., 24., 16.);
    let mut pixels = [255; 24 * 16 * 4];
    pixels[..3].fill(0);
    assert!(Mask::read(&pixels, 24, rect, &mut 383).is_none());
    assert!(Mask::read(&pixels, 24, rect, &mut 384).is_some());
    pixels[3] = 0;
    assert!(Mask::read(&pixels, 24, rect, &mut 384).is_none());
}
