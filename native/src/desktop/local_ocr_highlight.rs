//! A colored selection can hide light text from WinRT while leaving the end of
//! a line readable. Retry just one evidenced band, inside the existing OCR slot.
use otter_core::{
    native_ocr_text::{LineBox, OcrDocument, DEFAULT_MAX_DIM},
    pixels,
    viewport::checked_image_bytes,
};
use otter_media::native_ocr::{recognize, NativeOcrError};
use std::sync::atomic::{AtomicBool, Ordering};

fn luma(p: &[u8]) -> u16 {
    (11 * u16::from(p[0]) + 59 * u16::from(p[1]) + 30 * u16::from(p[2])) / 100
}

#[derive(Clone, Copy)]
struct Band {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
    floor: u16,
}

impl Band {
    fn same_row(self, line: &LineBox) -> bool {
        let overlap =
            (line.top + line.height).min(self.bottom as f64) - line.top.max(self.top as f64);
        overlap >= line.height.min((self.bottom - self.top) as f64) * 0.5
    }

    fn overlap(self, line: &LineBox) -> f64 {
        ((line.left + line.width).min(self.right as f64) - line.left.max(self.left as f64)).max(0.)
    }

    fn missing(self, doc: &OcrDocument) -> bool {
        let covered: f64 = doc
            .lines
            .iter()
            .filter(|l| self.same_row(l))
            .map(|l| self.overlap(l))
            .sum();
        covered < (self.right - self.left) as f64 * 0.4
    }

    // A flat button or a single bright divider is not a line of glyphs.
    fn has_strokes(self, width: usize, src: &[u8]) -> bool {
        let mut rows = 0;
        for part in 1..=3 {
            let y = self.top + part * (self.bottom - self.top) / 4;
            let mut bright = false;
            let mut runs = 0;
            let mut regions = 0u8;
            for x in self.left..self.right {
                let p = &src[(width * y + x) * 4..];
                let light = p[3] == 255 && luma(p) > self.floor + 42;
                if light && !bright {
                    runs += 1;
                    regions |= 1 << ((x - self.left) * 4 / (self.right - self.left));
                }
                bright = light;
            }
            if runs >= 8 && regions.count_ones() >= 3 {
                rows += 1;
            }
        }
        rows >= 2
    }
}

fn find_band(doc: &OcrDocument, src: &[u8], cancel: &AtomicBool) -> Option<Band> {
    let (w, h) = (doc.source_width as usize, doc.source_height as usize);
    let at = |x: usize, y: usize| &src[(w * y + x) * 4..][..4];
    // Ordinary pictures need only a sparse color check, never a second bitmap.
    let mut probes = 0;
    for y in (0..h).step_by(4) {
        if cancel.load(Ordering::Acquire) {
            return None;
        }
        let mut skip = 0;
        for x in (0..w - 32).step_by(32) {
            if x < skip {
                continue;
            }
            let p = at(x, y);
            let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
            if p[3] != 255 || hi - lo < 40 || !(70..=145).contains(&luma(p)) {
                continue;
            }
            let matches = |i, j| {
                let q = at(i, j);
                q[3] == 255 && (0..3).all(|c| p[c].abs_diff(q[c]) <= 8)
            };
            if !matches(x + 32, y) {
                continue;
            }
            probes += 1;
            if probes > 32 {
                return None;
            }
            // Allow short interruptions by ink but not large gaps between separate panels.
            let extend = |step: isize| {
                let mut last = x;
                let mut i = x;
                while let Some(next) = i.checked_add_signed(step) {
                    if next >= w || next.abs_diff(last) > 40 {
                        break;
                    }
                    i = next;
                    if matches(i, y) {
                        last = i;
                    }
                }
                last
            };
            let left = extend(-8);
            let right = (extend(8) + 8).min(w);
            skip = right;
            if right - left < 128 {
                continue;
            }
            let filled = |j| {
                (left..right).step_by(8).filter(|&i| matches(i, j)).count() * 16 >= right - left
            };
            if !filled(y) {
                continue;
            }
            let mut top = y;
            let mut bottom = y + 1;
            while top > 0 && bottom - top <= 64 && filled(top - 1) {
                top -= 1;
            }
            while bottom < h && bottom - top <= 64 && filled(bottom) {
                bottom += 1;
            }
            if !(8..=64).contains(&(bottom - top)) || right - left < (bottom - top) * 5 {
                continue;
            }
            let band = Band {
                left,
                right,
                top,
                bottom,
                floor: (luma(p) + 5).min(127),
            };
            if band.missing(doc) && band.has_strokes(w, src) {
                return Some(band);
            }
        }
    }
    None
}

// WinRT can return text with no mappable rectangle. Never reconstruct full_text
// from an incomplete set of lines, or replace neighboring rows from the retry.
fn complete(doc: &OcrDocument) -> bool {
    if doc.lines.is_empty() {
        return doc.full_text.is_empty();
    }
    doc.full_text
        .split('\n')
        .eq(doc.lines.iter().map(|l| l.text.as_str()))
}

fn merge(doc: &mut OcrDocument, retry: OcrDocument, band: Band, offset: usize) {
    if !complete(&retry) {
        return;
    }
    let Some(line) = retry
        .lines
        .into_iter()
        .filter_map(|mut l| {
            l.top += offset as f64;
            if !band.same_row(&l)
                || band.overlap(&l) < (band.right - band.left) as f64 * 0.65
                || l.height > (band.bottom - band.top) as f64 * 1.6
                || l.words.len() < 2
                || l.words.len() > 256
                || l.text.trim().is_empty()
            {
                return None;
            }
            for word in &mut l.words {
                word.top += offset as f64;
            }
            Some(l)
        })
        .max_by(|a, b| band.overlap(a).total_cmp(&band.overlap(b)))
    else {
        return;
    };

    // Replace a single residual fragment only when the new line encompasses it.
    // Multiple or partially overlapping columns are ambiguous; leave them alone.
    let mut replace = None;
    for (i, old) in doc.lines.iter().enumerate() {
        if !band.same_row(old)
            || line.left >= old.left + old.width
            || old.left >= line.left + line.width
        {
            continue;
        }
        if replace.is_some()
            || old.left < line.left - 2.
            || old.left + old.width > line.left + line.width + 2.
            || old.width * 1.5 > line.width
            || old.words.len() >= line.words.len()
        {
            return;
        }
        replace = Some(i);
    }
    if let Some(i) = replace {
        doc.lines[i] = line;
    } else if doc.lines.len() < 128 {
        let at = doc
            .lines
            .iter()
            .position(|old| {
                if band.same_row(old) {
                    old.left > line.left
                } else {
                    old.top > line.top
                }
            })
            .unwrap_or(doc.lines.len());
        doc.lines.insert(at, line);
    } else {
        return;
    }
    doc.full_text = doc
        .lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
}

pub(super) fn recover(
    doc: &mut OcrDocument,
    pixels: &[u8],
    prefer_zh: bool,
    cancel: &AtomicBool,
) -> Result<(), NativeOcrError> {
    retry_with(doc, pixels, cancel, |w, h, p| {
        recognize(w, h, p, prefer_zh, cancel)
    })
}

fn retry_with(
    doc: &mut OcrDocument,
    src: &[u8],
    cancel: &AtomicBool,
    read: impl FnOnce(u32, u32, &[u8]) -> Result<OcrDocument, NativeOcrError>,
) -> Result<(), NativeOcrError> {
    let check = || {
        if cancel.load(Ordering::Acquire) {
            Err(NativeOcrError::Cancelled)
        } else {
            Ok(())
        }
    };
    check()?;
    let (w, h) = (doc.source_width, doc.source_height);
    if !(160..=DEFAULT_MAX_DIM).contains(&w)
        || !(64..=DEFAULT_MAX_DIM).contains(&h)
        || checked_image_bytes(w, h) != Some(src.len())
        || doc.lines.len() > 128
        || doc.full_text.len() > 128 * 1024
        || !complete(doc)
    {
        return Ok(());
    }
    let Some(band) = find_band(doc, src, cancel) else {
        return check();
    };
    // Native-scale source coordinates: the sole transform is a vertical translation.
    // Keeping at least 64 rows avoids the tiny-snippet upscaler in plan_steps.
    let height = (band.bottom - band.top + 24).max(64).min(h as usize);
    let offset = ((band.top + band.bottom) / 2)
        .saturating_sub(height / 2)
        .min(h as usize - height);
    let stride = w as usize * 4;
    let len = stride * height;
    let Some(_lease) = pixels::reserve(len) else {
        return check();
    };
    let mut buf = Vec::with_capacity(len);
    for row in src[offset * stride..][..len].chunks_exact(stride) {
        check()?;
        for p in row.chunks_exact(4) {
            let gray = 255 - (luma(p).saturating_sub(band.floor) * 2).min(255) as u8;
            buf.extend_from_slice(&[gray, gray, gray, 255]);
        }
    }
    check()?;
    let result = read(w, height as u32, &buf);
    check()?;
    match result {
        Ok(retry) => merge(doc, retry, band, offset),
        Err(NativeOcrError::Cancelled) => return Err(NativeOcrError::Cancelled),
        Err(_) => {} // Optional rescue must not invalidate the first, successful pass.
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use otter_core::native_ocr_text::WordBox;

    fn page(color: [u8; 4], ink: bool) -> Vec<u8> {
        let mut image = [25, 25, 25, 255].repeat(384 * 144);
        for y in 48..68 {
            for x in 16..288 {
                let i = (y * 384 + x) * 4;
                let stroke = ink && (3..6).contains(&(x % 16)) && (51..65).contains(&y);
                image[i..i + 4].copy_from_slice(if stroke { &[248; 4] } else { &color });
                image[i + 3] = 255;
            }
        }
        image
    }

    fn line(text: &str, left: f64, top: f64, width: f64) -> LineBox {
        let unit = width / text.chars().count() as f64;
        LineBox {
            text: text.into(),
            left,
            top,
            width,
            height: 20.,
            words: text
                .char_indices()
                .enumerate()
                .map(|(i, (start, c))| WordBox {
                    byte_start: start,
                    byte_end: start + c.len_utf8(),
                    left: left + i as f64 * unit,
                    top: top + 2.,
                    width: unit,
                    height: 16.,
                })
                .collect(),
        }
    }

    fn document(height: u32, lines: Vec<LineBox>) -> OcrDocument {
        OcrDocument {
            source_width: 384,
            source_height: height,
            full_text: lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            lines,
        }
    }

    const COLOR: [u8; 4] = [42, 122, 80, 255];

    #[test]
    fn highlight_restores_missing_row_or_fragment_in_source_pixels_without_touching_neighbors() {
        let src = page(COLOR, true);
        let other = line("保留", 16., 76., 40.);
        let expected = line("甲乙x±", 16., 48., 328.);
        for fragment in [false, true] {
            let mut doc = document(144, vec![other.clone()]);
            if fragment {
                doc = document(144, vec![line("x±", 288., 48., 56.), other.clone()]);
            }
            retry_with(&mut doc, &src, &AtomicBool::new(false), |w, h, bytes| {
                assert_eq!((w, h), (384, 64));
                assert_eq!(bytes.len(), 384 * 64 * 4);
                let i = (32 * 384 + 16) * 4;
                assert_eq!(bytes[i], 255);
                assert_eq!(bytes[i + 12], 0);
                Ok(document(
                    h,
                    vec![line("甲乙x±", 16., 22., 328.), line("勿改", 16., 50., 40.)],
                ))
            })
            .unwrap();
            assert_eq!(doc, document(144, vec![expected.clone(), other.clone()]));
            assert_eq!(doc.full_text, "甲乙x±\n保留");
            let word = &doc.lines[0].words[3];
            assert_eq!(&doc.lines[0].text[word.byte_start..word.byte_end], "±");
        }
    }

    #[test]
    fn highlight_skips_plain_covered_or_unmapped_input() {
        let mut incomplete = document(144, vec![]);
        incomplete.full_text = "unmapped".into();
        for (mut doc, image) in [
            (document(144, vec![]), page([98, 98, 98, 255], true)),
            (document(144, vec![]), page(COLOR, false)),
            (
                document(144, vec![line("已有", 16., 48., 280.)]),
                page(COLOR, true),
            ),
            (incomplete, page(COLOR, true)),
        ] {
            let original = doc.clone();
            retry_with(&mut doc, &image, &AtomicBool::new(false), |_, _, _| {
                panic!("unneeded OCR")
            })
            .unwrap();
            assert_eq!(doc, original);
        }
    }

    #[test]
    fn highlight_failure_partial_overlap_and_cancellation_leave_first_pass_intact() {
        let src = page(COLOR, true);
        let baseline = document(144, vec![line("x±", 288., 48., 56.)]);
        let mut doc = baseline.clone();
        let cancel = AtomicBool::new(false);
        retry_with(&mut doc, &src, &cancel, |_, _, _| {
            Err(NativeOcrError::NoLanguagePack)
        })
        .unwrap();
        assert_eq!(doc, baseline);
        retry_with(&mut doc, &src, &cancel, |_, h, _| {
            Ok(document(h, vec![line("甲乙x", 16., 22., 288.)]))
        })
        .unwrap();
        assert_eq!(doc, baseline);
        let late = retry_with(&mut doc, &src, &cancel, |_, h, _| {
            cancel.store(true, Ordering::Release);
            Ok(document(h, vec![line("甲乙x±", 16., 22., 328.)]))
        });
        assert_eq!(late, Err(NativeOcrError::Cancelled));
        assert_eq!(doc, baseline);
    }
}
