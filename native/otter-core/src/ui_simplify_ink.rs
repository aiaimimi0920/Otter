//! Recover word footprints when local OCR misses small labels, prices or punctuation.
//! Thin strokes contrast with both neighbours; a single card edge does not.
use super::{InpaintError, OcrWordBox, PixelRect, MAX_PLACEHOLDERS};
use crate::translation_color_fit as color;
use std::collections::VecDeque;

const CONTRAST: u8 = 24;
const MAX_GAP: usize = 4;
const STRONG: u8 = 2;
const FAINT: u8 = 1;

fn stroke(c: u8, a: u8, b: u8) -> u8 {
    c.saturating_sub(a.max(b)).max(a.min(b).saturating_sub(c))
}

pub(super) fn word_boxes(
    source: &[u8],
    stride: usize,
    region: PixelRect,
    dividers: &[bool],
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<OcrWordBox>, InpaintError> {
    let (w, h) = (region.width, region.height);
    let mut luma = Vec::with_capacity(w * h);
    for y in region.y..region.bottom() {
        if (y - region.y) % 64 == 0 && cancelled() {
            return Err(InpaintError::Cancelled);
        }
        for x in region.x..region.right() {
            luma.push(color::lightness(color::read(source, stride, x, y)) as u8);
        }
    }
    let mut ink = vec![0u8; w * h];
    for y in 0..h {
        if y % 64 == 0 && cancelled() {
            return Err(InpaintError::Cancelled);
        }
        let mut last = None;
        let (mut start, mut end, mut hits) = (0, 0, 0);
        for x in 0..w {
            let i = y * w + x;
            if dividers[i] {
                last = None;
                hits = 0;
                continue;
            }
            let c = luma[i];
            let mut horizontal = 0;
            let hit = (1..=3).any(|r| {
                if x >= r && x + r < w {
                    horizontal = horizontal.max(stroke(c, luma[i - r], luma[i + r]));
                }
                horizontal >= CONTRAST
                    || (y >= r
                        && y + r < h
                        && stroke(c, luma[i - r * w], luma[i + r * w]) >= CONTRAST)
            });
            if !hit {
                // Keep weak strokes separate from ordinary glyphs. Only promote a
                // repeated pattern with contrast on both sides of each stem.
                if horizontal >= 5 {
                    if hits == 0 || i - end > 28 {
                        start = i;
                        hits = 0;
                    }
                    hits += 1;
                    if hits >= 8 && i - start >= 36 {
                        let from = if ink[start] == FAINT { end } else { start };
                        ink[from..=i].fill(FAINT);
                    }
                    end = i;
                }
                continue;
            }
            hits = 0;
            // Join letters on the same scanline without extending the two ends.
            if let Some(prev) = last {
                if i - prev <= MAX_GAP + 1 {
                    ink[prev..i].fill(STRONG);
                }
            }
            ink[i] = STRONG;
            last = Some(i);
        }
    }
    let mut words = Vec::new();
    let mut queue = VecDeque::new();
    for i in 0..ink.len() {
        let kind = ink[i];
        if kind == 0 {
            continue;
        }
        ink[i] = 0;
        queue.push_back(i);
        let (mut x0, mut x1, mut y0, mut y1) = (i % w, i % w, i / w, i / w);
        let mut count = 0;
        while let Some(p) = queue.pop_front() {
            count += 1;
            if count % 8192 == 0 && cancelled() {
                return Err(InpaintError::Cancelled);
            }
            let (x, y) = (p % w, p / w);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let n = ny * w + nx;
                    if ink[n] == kind {
                        ink[n] = 0;
                        if queue.len() >= super::MAX_CC_QUEUE {
                            return Err(InpaintError::Budget);
                        }
                        queue.push_back(n);
                    }
                }
            }
        }
        if kind == FAINT {
            let Some(bounds) = faded_bounds(&luma, dividers, w, h, (x0, y0, x1, y1)) else {
                continue;
            };
            (x0, y0, x1, y1) = bounds;
        }
        let (width, height) = (x1 - x0 + 1, y1 - y0 + 1);
        // Reject isolated specks, long rules, and dense photographic regions.
        // A three-dot menu or inline ellipsis may form a single thin run
        // after horizontal joining. Require three separated islands, not a rule.
        let dots = (12..=22).contains(&width)
            && (2..=4).contains(&height)
            && x0 > 0
            && x1 + 1 < w
            && (y0..=y1).any(|y| {
                let row = &luma[y * w..(y + 1) * w];
                let bg = row[x0 - 1];
                bg.abs_diff(row[x1 + 1]) < 5
                    && (x0..=x1)
                        .filter(|&x| {
                            row[x].abs_diff(bg) >= CONTRAST && row[x - 1].abs_diff(bg) < CONTRAST
                        })
                        .count()
                        == 3
            });
        let punctuation = dots || ((2..=12).contains(&width) && (1..=4).contains(&height));
        // A single CJK cell, line number or shortcut key need not be wider than
        // it is tall. Require a compact stroke cluster on a quiet background so
        // isolated texture in illustrations does not become a field of bars.
        let glyph = (1..=24).contains(&width)
            && (5..=26).contains(&height)
            && (width * 4 >= height || height <= 12)
            && count >= 7
            && count * 6 >= width * height
            && quiet_frame(&luma, w, h, x0, x1, y0, y1);
        if !punctuation
            && !glyph
            && (!(5..=40).contains(&height)
                || width < 10
                || width * 4 < height * 5
                || count * 5 < width * height)
        {
            continue;
        }
        if words.len() >= MAX_PLACEHOLDERS * 4 {
            return Err(InpaintError::Budget);
        }
        let mut rect = PixelRect {
            x: region.x + x0,
            y: region.y + y0,
            width,
            height,
        };
        if dots && y0 >= 2 && y1 + 2 < h {
            rect.y -= 2;
            rect.height += 4;
        }
        if kind == STRONG && !punctuation && y1 + 4 < h {
            // Descenders and detached underscores may be only one pixel high. Look
            // just below the baseline for short runs, never extend across a rule.
            for y in y1 + 1..=(y1 + 3).min(h - 3) {
                let mut start = None;
                let end = (x1 + 10).min(w - 1);
                for x in x0.saturating_sub(2)..=end {
                    let i = y * w + x;
                    if x < end && !dividers[i] && luma[i].abs_diff(luma[i + 2 * w]) >= CONTRAST {
                        start.get_or_insert(x);
                    } else if let Some(left) = start.take() {
                        if left <= x1 + 4 && (2..=10).contains(&(x - left)) {
                            rect = rect.union(PixelRect {
                                x: region.x + left,
                                y: region.y + y,
                                width: x - left,
                                height: 1,
                            });
                        }
                    }
                }
            }
        }
        if kind == STRONG && width >= height * 2 && (14..=40).contains(&height) {
            // Descenders may already have expanded the box in either direction.
            let end = x1 + 1 + terminal_mark(&luma, dividers, w, x1 + 1, y0, height);
            rect.width = rect.width.max(region.x + end - rect.x);
        }
        words.push(OcrWordBox {
            rect,
            text_height: rect.height as u32,
        });
    }
    Ok(words)
}

// A thick exclamation mark can lose both its stem and dot to the small-ink
// filter. Require a narrow detached ending with clear paper on either side.
fn terminal_mark(
    luma: &[u8],
    rules: &[bool],
    stride: usize,
    x: usize,
    y: usize,
    h: usize,
) -> usize {
    let limit = (stride - x).min(h / 2 + 5);
    if limit < 5 {
        return 0;
    }
    let paper = luma[y * stride + x];
    let mut start = None;
    let mut rows = 0u64;
    for offset in 0..limit {
        let mut column = 0u64;
        for dy in 0..h {
            let i = (y + dy) * stride + x + offset;
            if rules[i] {
                return 0;
            }
            if luma[i].abs_diff(paper) >= CONTRAST {
                column |= 1 << dy;
            }
        }
        if column != 0 {
            start.get_or_insert(offset);
            rows |= column;
        } else if let Some(left) = start {
            let stem = rows >> rows.trailing_zeros();
            let length = stem.trailing_ones();
            let tail = stem >> length;
            if left >= 1
                && (2..=5).contains(&(offset - left))
                && length as usize >= h / 2
                && (1..=4).contains(&tail.trailing_zeros())
                && (2..=5).contains(&tail.count_ones())
            {
                return offset;
            }
            break;
        }
    }
    0
}

// Verify the paper above and below before following the last few fading rows.
// Reject textured slabs, nearby controls and any crossing structural rule.
fn faded_bounds(
    luma: &[u8],
    dividers: &[bool],
    w: usize,
    h: usize,
    (x0, y0, x1, y1): (usize, usize, usize, usize),
) -> Option<(usize, usize, usize, usize)> {
    if !(3..=29).contains(&(y1 - y0)) || x1 - x0 > 1024 || y0 < 8 || y1 + 8 >= h {
        return None;
    }
    let bg = luma[(y0 - 8) * w + x0];
    let (mut left, mut top, mut right, mut bottom) = (x0, y0, x1, y1);
    let mut count = 0;
    for y in y0 - 8..=y1 + 8 {
        for x in x0.saturating_sub(12)..=(x1 + 12).min(w - 1) {
            let i = y * w + x;
            let d = bg.abs_diff(luma[i]);
            if dividers[i] || d >= CONTRAST {
                return None;
            }
            if d < 2 {
                continue;
            }
            if y == y0 - 8 || y == y1 + 8 {
                return None;
            }
            count += 1;
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
        }
    }
    (count * 5 < 3 * (right - left + 1) * (bottom - top + 1)).then_some((left, top, right, bottom))
}

// A dash alone can be a table cell. Require text on both sides of the same
// row and a column aligned above and below. Never promote a freestanding rule.
pub(super) fn recover_table_dashes(groups: &mut [(PixelRect, u32)], region: PixelRect) {
    groups.sort_unstable_by_key(|(r, _)| (r.y, r.x));
    for i in 0..groups.len() {
        let (dash, _) = groups[i];
        if dash.height > 2 || !(3..=9).contains(&dash.width) {
            continue;
        }
        let (mut left, mut right, mut above, mut below) = (false, false, false, false);
        for &(r, th) in &groups[i.saturating_sub(24)..(i + 25).min(groups.len())] {
            if th < 6 || !(6..=22).contains(&r.height) || r.width < 8 {
                continue;
            }
            if (r.y..r.bottom()).contains(&dash.y) {
                left |= r.right() < dash.x;
                right |= r.x > dash.right();
            } else if r.x.abs_diff(dash.x) <= 6 && r.y.abs_diff(dash.y) <= 42 {
                above |= r.bottom() <= dash.y;
                below |= r.y >= dash.bottom();
            }
        }
        if left
            && right
            && above
            && below
            && dash.y >= region.y + 4
            && dash.y + 5 <= region.bottom()
        {
            groups[i].0 = PixelRect {
                y: dash.y - 4,
                height: 9,
                ..dash
            };
        }
    }
}

fn quiet_frame(
    luma: &[u8],
    w: usize,
    h: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> bool {
    let left = x0.saturating_sub(1);
    let right = (x1 + 1).min(w - 1);
    let top = y0.saturating_sub(1);
    let bottom = (y1 + 1).min(h - 1);
    let bg = luma[top * w + left];
    let mut noise = 0;
    for x in left..=right {
        for y in [top, bottom] {
            noise += usize::from(luma[y * w + x].abs_diff(bg) >= CONTRAST);
        }
    }
    for y in top + 1..bottom {
        for x in [left, right] {
            noise += usize::from(luma[y * w + x].abs_diff(bg) >= CONTRAST);
        }
    }
    noise * 3 <= right - left + bottom - top
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::magic_inpaint::composite_patch;

    #[test]
    fn faded_text_on_flat_paper_is_covered_but_rules_dots_and_gradients_are_not() {
        let region = PixelRect {
            x: 4,
            y: 2,
            width: 192,
            height: 80,
        };
        for paper in [10u8, 249] {
            let mut buf = [paper, paper, paper, 255].repeat(200 * 84);
            let mut mark = |x: usize, y: usize, delta: u8| {
                let i = (y * 200 + x) * 4;
                buf[i..i + 3].fill(if paper < 128 {
                    paper + delta
                } else {
                    paper - delta
                });
            };
            for x in (26..130).step_by(9) {
                for y in 20..31 {
                    mark(x, y, 32 - y as u8);
                    mark(x + 1, y, 32 - y as u8);
                    if y == 20 || y == 24 {
                        for dx in 2..6 {
                            mark(x + dx, y, 32 - y as u8);
                        }
                    }
                }
            }
            for x in 4..196 {
                mark(x, 46, 12);
                for y in 54..78 {
                    mark(x, y, (x / 16) as u8);
                }
            }
            for y in 20..32 {
                mark(170, y, 10);
            }
            let result = simplify(
                &Pixels::from(buf),
                (200, 84),
                region,
                SimplifyScope::Region,
                SimplifyPalette::Auto,
                2,
                &[],
                || false,
            )
            .unwrap();
            assert_eq!(result.placeholders.len(), 1, "paper={paper}");
            let patch = &result.patches[0];
            for y in 2..82 {
                for x in 4..196 {
                    let alpha = patch.pixels[((y - 2) * 192 + x - 4) * 4 + 3];
                    if (26..=126).contains(&x) && (20..31).contains(&y) {
                        assert_eq!(alpha, 255, "missed {x},{y}");
                    }
                    if x >= 150 || y >= 44 {
                        assert_eq!(alpha, 0, "outside {x},{y}");
                    }
                }
            }
        }
    }

    #[test]
    fn ui_simplify_recovers_short_keys_and_glyph_feet_without_swallowing_rules() {
        let area = PixelRect {
            x: 0,
            y: 0,
            width: 160,
            height: 64,
        };
        for dark in [false, true] {
            let tone = |c: u8| {
                let n = if dark { 255 - c } else { c };
                [n, n, n, 255]
            };
            let mut buf = tone(255).repeat(160 * 64);
            let mut draw = |x: usize, y: usize, w: usize, h: usize, c| {
                for row in y..y + h {
                    for col in x..x + w {
                        let i = (row * 160 + col) * 4;
                        buf[i..i + 4].copy_from_slice(&tone(c));
                    }
                }
            };
            draw(15, 11, 2, 11, 31);
            draw(15, 11, 6, 2, 31);
            draw(15, 16, 5, 1, 31);
            draw(27, 15, 5, 1, 31);
            draw(27, 18, 5, 1, 31);
            draw(17, 24, 6, 1, 31);
            for x in (80..104).step_by(5) {
                draw(x, 9, 2, 12, 31);
            }
            draw(80, 20, 24, 1, 31);
            draw(80, 21, 24, 1, 56);
            draw(80, 38, 24, 1, 56);
            draw(0, 48, 160, 2, 100);
            draw(136, 18, 1, 1, 31);
            let source = Pixels::from(buf.clone());
            for grain in 1..=3 {
                let result = simplify(
                    &source,
                    (160, 64),
                    area,
                    SimplifyScope::Region,
                    SimplifyPalette::Auto,
                    grain,
                    &[],
                    || false,
                )
                .unwrap();
                let mut out = buf.clone();
                for patch in &result.patches {
                    composite_patch(&mut out, 160, patch);
                }
                assert_eq!(
                    result.placeholders.len(),
                    2,
                    "dark={dark} grain={grain}: {:?}",
                    result.placeholders
                );
                for (i, p) in buf.chunks_exact(4).enumerate() {
                    let q = &out[i * 4..i * 4 + 4];
                    if i / 160 >= 32 || i % 160 >= 120 {
                        assert_eq!(q, p, "changed rule/speck at {i}");
                    } else if p != tone(255) {
                        assert_ne!(q, p, "residual ink at {i} dark={dark} grain={grain}");
                    }
                }
            }
        }
    }
}
