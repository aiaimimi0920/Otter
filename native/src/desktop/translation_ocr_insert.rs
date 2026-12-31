//! Insert into the photograph of a line, rather than reprinting the OCR
//! transcript. In particular a misread character must never become visible
//! just because another word in the same line was edited.
use super::{Edit, Line, PixelRect, Source};
use otter_core::translation_color_fit::{ocr, Rgb};
use std::ops::Range;
use windows::core::Result;

// Limit the number of clips / DrawTextLayout calls per frame. More complex
// edits still use normal replacement shaping. Both input cursors only advance.
fn additions(old: &[u16], new: &[u16]) -> Option<Vec<(usize, Range<usize>)>> {
    if old.is_empty() || new.len() <= old.len() {
        return None;
    }
    let mut spans = Vec::new();
    let (mut i, mut j) = (0, 0);
    while j < new.len() {
        if old.get(i) == Some(&new[j]) {
            i += 1;
            j += 1;
            continue;
        }
        if spans.len() == 16 {
            return None;
        }
        let start = j;
        while j < new.len() && old.get(i) != Some(&new[j]) {
            j += 1;
        }
        spans.push((i, start..j));
    }
    (i == old.len()).then_some(spans)
}

impl Source {
    // ClearType and touching CJK characters often have no completely empty
    // column. A vertical seam is cheap where little ink crosses *both* sides.
    // Bound the search to a fraction of a cell so it cannot skip a character.
    fn seam(&self, predicted: f32, advance: f32) -> Option<usize> {
        let r = self.rect;
        let at = predicted.round() as usize;
        let radius = (advance * 0.38).min(r.height as f32 * 0.4).clamp(1., 12.) as usize;
        let distance = |p: &[u8]| -> usize {
            [p[2], p[1], p[0]]
                .into_iter()
                .zip(self.paper)
                .map(|(a, b)| usize::from(a.abs_diff(b)))
                .sum()
        };
        let left = at.saturating_sub(radius).max(1);
        let right = (at + radius).min(r.width.saturating_sub(1));
        let mut best = None;
        for col in left..=right {
            let mut crossing = 0;
            for y in r.y..r.bottom() {
                let i = (y * self.size.0 as usize + r.x + col) * 4;
                let pair = &self.pixels[i - 4..i + 4];
                if pair[3] != 255 || pair[7] != 255 {
                    return None;
                }
                crossing += distance(pair).min(distance(&pair[4..]));
            }
            let score = crossing + at.abs_diff(col) * 24;
            if best.is_none_or(|(cost, _)| score < cost) {
                best = Some((score, col));
            }
        }
        best.map(|(_, col)| col)
    }

    fn adjacent_ink(&self, col: usize, at: usize) -> Option<Rgb> {
        let r = self.rect;
        // A trailing thin chevron has mostly antialiased pixels; include the
        // preceding body glyph when sampling an insertion just after it.
        let chevron = matches!(
            at.checked_sub(1).and_then(|i| self.original.get(i)),
            Some(0x3e | 0x203a | 0xff1e)
        );
        let left = col.saturating_sub(if chevron { r.height * 2 } else { r.height })..col;
        let right = col..(col + r.height).min(r.width);
        let sample = |span: Range<usize>| {
            let cell = PixelRect {
                x: r.x + span.start,
                width: span.len(),
                ..r
            };
            ocr::sample(&self.pixels, self.size.0 as usize, cell, self.paper)
        };
        if at == 0 || matches!(self.original[at - 1], 0x20 | 0x3000 | 0xff0c | 0x3002) {
            sample(right).or_else(|| sample(left))
        } else {
            sample(left).or_else(|| sample(right))
        }
    }

    pub(super) unsafe fn insertions(
        &self,
        text: &[u16],
        old: &Line,
        new: &Line,
        scale: f32,
    ) -> Result<Option<(Edit, usize)>> {
        let Some(spans) = additions(&self.original, text) else {
            return Ok(None);
        };
        let r = self.rect;
        let mut edit = Edit::plain(r.width..r.width);
        let (mut start, mut advance) = (0, 0.0);
        let mut shifted = 0;
        for (at, span) in spans {
            let (Some(a), Some(b), Some(c)) =
                (old.edge(at)?, new.edge(span.start)?, new.edge(span.end)?)
            else {
                return Ok(None);
            };
            let seam = if at == 0 {
                0
            } else if at == old.len {
                r.width
            } else {
                let (Some(l), Some(h)) = (old.edge(at - 1)?, old.edge(at + 1)?) else {
                    return Ok(None);
                };
                let Some(seam) = self.seam(a * scale, (a - l).min(h - a) * scale) else {
                    return Ok(None);
                };
                seam
            };
            // Consecutive cuts must leave all the intervening source cells.
            if shifted > 0 {
                if seam <= start {
                    return Ok(None);
                }
                edit.moves.push((start..seam, start + shifted));
            }
            let left = seam + shifted;
            advance += (c - b) * scale;
            shifted = advance.round() as usize;
            let right = seam + shifted;
            if right <= left || r.width + shifted > self.width {
                return Ok(None);
            }
            let offset = left as i32 - (b * scale).round() as i32;
            edit.inks
                .insert(left..right, r.height, self.adjacent_ink(seam, at), offset);
            edit.ink.start = edit.ink.start.min(left);
            edit.ink.end = right;
            start = seam;
        }
        if start < r.width {
            edit.moves.push((start..r.width, start + shifted));
        }
        Ok(Some((edit, r.width + shifted)))
    }
}
