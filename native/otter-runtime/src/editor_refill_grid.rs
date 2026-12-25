//! Recover the phase and advance of a short full-width line, without OCR.
//! Only look around the first erased ink. Short glyphs like 二 share their
//! neighbours' line box, not the bounding box of their two strokes.
use super::{Color, Point, RefillHint};
use std::ops::Range;

pub(super) fn fit(
    src: &[u8],
    stride: usize,
    first: usize,
    ink: Range<usize>,
    paper: [u8; 3],
    color: Color,
) -> Option<RefillHint> {
    let height = src.len() / 4 / stride;
    let pixels = src.as_chunks::<4>().0;
    let light = |b, g, r| (u32::from(b) + 2 * u32::from(g) + u32::from(r)) / 4;
    let base = light(paper[0], paper[1], paper[2]);
    let contrast = light(color.2, color.1, color.0).abs_diff(base);
    if contrast < 56 {
        return None;
    }
    let start = first.saturating_sub(160);
    let end = (first + 160).min(stride);
    let origin = first - start;
    let delta = |x: usize, y: usize| {
        let [b, g, r, a] = pixels[y * stride + start + x];
        if a != 255 {
            0
        } else {
            light(b, g, r).abs_diff(base).min(contrast)
        }
    };
    let span = end - start;
    let occupied = |y| {
        (0..span)
            .filter(|&x| delta(x, y) * 3 >= contrast)
            .nth(2)
            .is_some()
    };
    let mut top = ink.start;
    let mut bottom = ink.end;
    while top > 0 && bottom - top < 72 && occupied(top - 1) {
        top -= 1;
    }
    while bottom < height && bottom - top < 72 && occupied(bottom) {
        bottom += 1;
    }
    let h = bottom - top;
    if !(10..=68).contains(&h) || (top..bottom).any(|y| !occupied(y)) {
        return None;
    }
    let mut peak = vec![0; span];
    let mut mass = vec![0; span + 1];
    for x in 0..span {
        mass[x + 1] = mass[x];
        for y in top..bottom {
            let d = delta(x, y);
            peak[x] = peak[x].max(d * 100 / contrast);
            mass[x + 1] += usize::from(d * 2 >= contrast);
        }
    }
    // Require several independently supported seams and occupied cells. A
    // single narrow gap between radicals cannot establish character spacing.
    let mut best = None;
    for pitch in h.saturating_sub(1)..=h + h / 5 + 1 {
        for x in origin.saturating_sub(pitch / 3)..=(origin + 1).min(span - 1) {
            let mut score = 0i32;
            let mut cells = 0;
            let mut seams = 0;
            let mut left = span;
            let mut right = 0;
            for i in -6isize..=6 {
                let Some(a) = x.checked_add_signed(i * pitch as isize) else {
                    continue;
                };
                let b = a + pitch;
                if b > span || (mass[b] - mass[a]) * 9 < pitch * h {
                    continue;
                }
                let width = (a..b).filter(|&j| peak[j] >= 40).count();
                if width * 4 < pitch * 3 {
                    continue;
                }
                cells += 1;
                left = left.min(a);
                right = right.max(b);
                // Grayscale antialiasing can leave no empty column. A seam
                // still has little ink on both sides even if a serif reaches it.
                let before = a.saturating_sub(1);
                let density = (mass[a + 1] - mass[before]) * 100 / (2 * h);
                let edge = (peak[before] + peak[a]) / 2;
                if peak[a] < 45 || (edge < 92 && density < 24) {
                    seams += 1;
                }
                score += 118 - edge as i32 - 2 * density as i32;
                if peak[a] < 25 {
                    score += 30;
                }
            }
            if seams < 3 || seams * 2 < cells || right < x || left > x + pitch || score < 90 {
                continue;
            }
            score -= pitch.abs_diff(h + 1) as i32 * 4;
            if best.is_none_or(|(s, _, _, _, _)| score > s) {
                best = Some((score, pitch, x, left, right));
            }
        }
    }
    let (_, pitch, x, left, right) = best?;
    // Estimate weight from short cross-sections, discarding long bars and
    // intersections. Density alone would classify a complex regular glyph as bold.
    let mut total_width = 0;
    let mut count = 0;
    let mut observe = |len: usize| {
        if len != 0 && len <= pitch.div_ceil(5) {
            total_width += len;
            count += 1;
        }
    };
    for y in top..bottom {
        let mut run = 0;
        for x in left..right {
            if delta(x, y) * 2 >= contrast {
                run += 1;
            } else {
                observe(run);
                run = 0;
            }
        }
        observe(run);
    }
    for x in left..right {
        let mut run = 0;
        for y in top..bottom {
            if delta(x, y) * 2 >= contrast {
                run += 1;
            } else {
                observe(run);
                run = 0;
            }
        }
        observe(run);
    }
    if count < 16 {
        return None;
    }
    Some(RefillHint {
        color,
        font_size: pitch as f32,
        grid_bold: Some(total_width * 1000 >= count * pitch * 108),
        baseline: Point {
            x: (start + x) as f32,
            // The common CJK UI face has about 27/32 em from the top
            // of the ink to the alphabetic baseline (16–32 px samples).
            y: top as f32 + (pitch as f32 * 27. / 32.).round(),
        },
    })
}
