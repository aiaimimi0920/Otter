//! Independent display-math proposals. WinRT may omit a whole equation, so
//! neither words nor rows are required. Only optical verification may accept it.
use super::{Area, OcrDocument};

fn level(p: &[u8]) -> u16 {
    u16::from(p[0]) + u16::from(p[1]) + u16::from(p[2])
}

struct Page<'a> {
    pixels: &'a [u8],
    stride: usize,
    paper: u16,
}

impl Page<'_> {
    fn ink(&self, p: &[u8]) -> bool {
        p[3] == 255 && level(p).abs_diff(self.paper) > 120
    }

    fn at(&self, x: usize, y: usize) -> bool {
        self.ink(&self.pixels[self.stride * y + x * 4..])
    }

    fn cells(&self, row: Band, guide: &[bool], out: &mut Vec<Area>) {
        // Split a table row at gutters, not at the spaces between glyphs.
        let gutter = 24.max(2 * (row.b - row.t));
        let mut start = row.l;
        let mut end = row.l;
        for x in row.l..row.r {
            if guide[x] || !(row.t..row.b).any(|y| self.at(x, y)) {
                continue;
            }
            if x - end >= gutter {
                self.cell(&row, start, end, guide, out);
                if out.len() >= 24 {
                    return;
                }
                start = x;
            }
            end = x + 1;
        }
        self.cell(&row, start, end, guide, out);
    }

    fn cell(&self, row: &Band, l: usize, r: usize, guide: &[bool], out: &mut Vec<Area>) {
        let mut cell = Band {
            l,
            r,
            t: row.b,
            b: row.t,
        };
        let mut count = 0;
        let mut stroke = 0;
        for y in row.t..row.b {
            let mut run = 0;
            for x in l..r {
                if !guide[x] && self.at(x, y) {
                    cell.t = cell.t.min(y);
                    cell.b = y + 1;
                    count += 1;
                    run += 1;
                    stroke = stroke.max(run);
                } else {
                    run = 0;
                }
            }
        }
        if count > 0 {
            out.extend(cell.candidate(self, count, stroke));
        }
    }

    // Trim an isolated, dense, round list marker. A decimal point or an
    // operand with an ordinary inter-character gap is not a list marker.
    fn content_start(&self, row: &Band) -> usize {
        let h = row.b - row.t;
        let mut top = row.b;
        let mut bottom = row.t;
        let mut count = 0;
        let mut x = row.l;
        while x < row.r {
            let before = count;
            for y in row.t..row.b {
                if self.at(x, y) {
                    top = top.min(y);
                    bottom = bottom.max(y + 1);
                    count += 1;
                }
            }
            if count == before {
                break;
            }
            x += 1;
            if (x - row.l) * 2 > h {
                return row.l;
            }
        }
        let w = x - row.l;
        let d = bottom - top;
        if w < 2
            || w.abs_diff(d) * 3 > w
            || count * 2 < w * d
            || (top + bottom).abs_diff(row.t + row.b) * 2 > h
        {
            return row.l;
        }
        (x..row.r)
            .find(|&i| (row.t..row.b).any(|y| self.at(i, y)))
            .filter(|&i| i - x >= w.max(h / 3))
            .unwrap_or(row.l)
    }
}

struct Band {
    l: usize,
    r: usize,
    t: usize,
    b: usize,
}

impl Band {
    // Keep detached horizontal strokes such as the lower bar in ≥. Only a
    // short fragment inside a nearby row may bridge a larger vertical gap.
    fn extend(&mut self, next: &Self) -> bool {
        let gap = next.t - self.b;
        let (a, b) = (self.b - self.t, next.b - next.t);
        if gap > 0
            && (a.min(b) * 3 > a.max(b)
                || gap * 6 > a.max(b)
                || self.r <= next.l
                || next.r <= self.l)
        {
            return false;
        }
        self.l = self.l.min(next.l);
        self.r = self.r.max(next.r);
        self.b = next.b;
        true
    }

    fn candidate(&self, page: &Page<'_>, count: usize, stroke: usize) -> Option<Area> {
        let h = self.b - self.t;
        let width = self.r - self.l;
        // Reserve the one-pixel margin used by the verifier. Reject dense
        // paragraphs, dividers and rows with no operator-length stroke. Long
        // lines of mixed prose should stay with the word-based inline path.
        let fill = if width > h * 16 { 5 } else { 3 };
        if !(7..=158).contains(&h)
            || width > 1022
            || width > h * 22
            || (width + 2) * (h + 2) > 65536
            || count * fill > width * h
            || stroke < 5.max(h / 2)
        {
            return None;
        }
        let left = page.content_start(self);
        let w = self.r - left;
        // Even a short relation can be almost square after removing its marker.
        (w >= h).then(|| Area::new(left as f64, self.t as f64, w as f64, h as f64))
    }
}

pub(super) fn detect(doc: &OcrDocument, pixels: &[u8]) -> Vec<Area> {
    let (w, h) = (doc.source_width as usize, doc.source_height as usize);
    if pixels.len() > 4096 * 2160 * 4
        || otter_core::viewport::checked_image_bytes(doc.source_width, doc.source_height)
            != Some(pixels.len())
    {
        return Vec::new();
    }
    // Estimate paper from a bounded grid rather than a possibly decorated
    // corner. Fail closed on photographs or transparent backgrounds.
    let stride = w * 4;
    let mut levels = [0u16; 766];
    let mut samples = 0;
    for row in pixels.chunks_exact(stride).step_by(h.div_ceil(64)) {
        for p in row.chunks_exact(4).step_by(w.div_ceil(128)) {
            samples += 1;
            if p[3] == 255 {
                levels[level(p) as usize] += 1;
            }
        }
    }
    let (paper, &count) = levels.iter().enumerate().max_by_key(|(_, v)| *v).unwrap();
    if count * 3 < samples {
        return Vec::new();
    }
    let page = Page {
        pixels,
        stride,
        paper: paper as u16,
    };
    // A vertical frame would otherwise join every row in the document.
    let guide: Vec<_> = (0..w)
        .map(|x| h >= 96 && (0..24).filter(|&i| page.at(x, i * h / 24)).count() >= 18)
        .collect();
    let mut bands = Vec::<Band>::new();
    for (y, row) in pixels.chunks_exact(stride).enumerate() {
        let mut band = Band {
            l: w,
            r: 0,
            t: y,
            b: y + 1,
        };
        for (x, p) in row.chunks_exact(4).enumerate() {
            if !guide[x] && page.ink(p) {
                band.l = band.l.min(x);
                band.r = x + 1;
            }
        }
        if band.r == 0 {
            continue;
        }
        if let Some(prev) = bands.last_mut().filter(|b| b.b == y) {
            prev.extend(&band);
        } else {
            bands.push(band);
        }
    }
    let mut out = Vec::new();
    let mut bands = bands.into_iter().peekable();
    while let Some(mut band) = bands.next() {
        while bands.next_if(|b| band.extend(b)).is_some() {}
        page.cells(band, &guide, &mut out);
        if out.len() >= 24 {
            break;
        }
    }
    out
}

#[cfg(test)]
#[test]
fn local_ocr_math_regions_find_unread_rows_and_keep_detached_marks() {
    for (scale, paper, ink) in [(1, 18u8, 246u8), (2, 255, 0), (3, 36, 230)] {
        let (w, h) = (140 * scale, 112 * scale);
        let doc = OcrDocument {
            source_width: w as u32,
            source_height: h as u32,
            full_text: String::new(),
            lines: vec![],
        };
        let mut pixels = [paper, paper, paper, 255].repeat(w * h);
        assert!(detect(&doc, &pixels).is_empty());
        for (l, t, width, height) in [
            (1, 0, 1, 112), // vertical frame
            (7, 7, 100, 9), // dense heading
            (8, 32, 6, 6),  // detached marker
            (30, 26, 2, 18),
            (38, 32, 14, 2),
            (38, 40, 14, 2),
            (59, 26, 2, 18),
            (38, 45, 14, 2), // detached bar just below the operands
            (30, 48, 2, 20), // next row, just as close but not a bar
            (37, 57, 30, 2),
            (72, 48, 2, 20),
            (124, 28, 13, 15), // status column with a different baseline
            (124, 51, 13, 15),
            (3, 83, 120, 12),
        ] {
            for y in t * scale..(t + height) * scale {
                for x in l * scale..(l + width) * scale {
                    let p = (y * w + x) * 4;
                    pixels[p..p + 3].fill(ink);
                }
            }
        }
        let areas: Vec<_> = detect(&doc, &pixels)
            .into_iter()
            .map(|a| [a.l, a.t, a.r, a.b].map(|v| v / scale as f64))
            .collect();
        assert_eq!(
            areas,
            [[30., 26., 61., 47.], [30., 48., 74., 68.]],
            "scale={scale}"
        );
        assert!(detect(&doc, &pixels[1..]).is_empty());
        for pixel in pixels.chunks_exact_mut(4) {
            pixel[3] = 0;
        }
        assert!(detect(&doc, &pixels).is_empty());
    }
}
