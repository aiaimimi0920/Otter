//! Recover the hit box of a displayed fraction even when Windows reads only
//! the numerator, part of the denominator and an exponent. Pixels determine
//! geometry only; the selected string comes exclusively from the OCR lines.
use super::{Area, Kind, OcrDocument, Run};

pub(super) struct Raster<'a> {
    width: usize,
    height: usize,
    pixels: &'a [u8],
}

impl<'a> Raster<'a> {
    pub(super) fn new(doc: &OcrDocument, pixels: &'a [u8]) -> Option<Self> {
        (otter_core::viewport::checked_image_bytes(doc.source_width, doc.source_height)
            == Some(pixels.len()))
        .then_some(Self {
            width: doc.source_width as usize,
            height: doc.source_height as usize,
            pixels,
        })
    }

    fn luma(&self, x: usize, y: usize) -> u8 {
        let px = &self.pixels[(y * self.width + x) * 4..];
        ((px[0] as u16 + 2 * px[1] as u16 + px[2] as u16) / 4) as u8
    }

    // Require a short, contrasting rule between aligned pieces. Two lines of
    // numbers in a table, or a divider crossing the window, are not a fraction.
    fn rule(&self, upper: Area, lower: Area, em: usize) -> bool {
        let x = ((upper.l + upper.r) * 0.5) as usize;
        let radius = em * 4;
        let lo = x.saturating_sub(radius);
        let hi = (x + radius).min(self.width);
        let dy = (em / 6).max(2);
        let start = (upper.b as usize).max(dy);
        let end = (lower.t.ceil() as usize).min(self.height.saturating_sub(dy));
        if x >= hi {
            return false;
        }
        (start..end).any(|y| {
            let stroke = |x| {
                let v = self.luma(x, y);
                let (a, b) = (self.luma(x, y - dy), self.luma(x, y + dy));
                (v > a.max(b).saturating_add(42)) || (v.saturating_add(42) < a.min(b))
            };
            if !stroke(x) {
                return false;
            }
            let l = (lo..x).rev().take_while(|&x| stroke(x)).count();
            let r = (x..hi).take_while(|&x| stroke(x)).count();
            l + r >= em && l < radius && r < radius && l + r <= em * 6
        })
    }

    pub(super) fn ink(&self, x: usize, area: Area) -> bool {
        if x >= self.width {
            return false;
        }
        let top = area.t as usize;
        let bottom = (area.b.ceil() as usize).min(self.height);
        let (mut lo, mut hi) = (255u8, 0u8);
        for y in top..bottom {
            let v = self.luma(x, y);
            lo = lo.min(v);
            hi = hi.max(v);
            if hi - lo > 48 {
                return true;
            }
        }
        false
    }

    fn extent(&self, area: Area, em: usize) -> Area {
        let left = area.l as usize;
        let right = (area.r.ceil() as usize).min(self.width);
        // Follow connected glyph columns outwards from the fraction, crossing
        // small gaps such as the whitespace around '=' but not whole columns.
        let mut a = area;
        for x in (left.saturating_sub(14 * em)..left).rev() {
            if a.l - x as f64 > (em + 1) as f64 {
                break;
            }
            if self.ink(x, area) {
                a.l = x as f64;
            }
        }
        for x in right..(right + 14 * em).min(self.width) {
            if x as f64 - a.r > em as f64 {
                break;
            }
            if self.ink(x, area) {
                a.r = (x + 1) as f64;
            }
        }
        a
    }
}

fn short(s: &str) -> bool {
    s.chars().count() <= 12
        && s.chars()
            .any(|c| c.is_ascii_alphanumeric() || matches!(c, 'Α'..='ω'))
        && !s.contains([':', '@'])
}

pub(super) fn group(doc: &OcrDocument, raster: &Raster<'_>, runs: &mut Vec<Run>) {
    let lines = &doc.lines[..doc.lines.len().min(128)];
    let mut used = [false; 128];
    let mut attempts = 0;
    for (i, line) in lines.iter().enumerate() {
        if used[i]
            || !short(&line.text)
            || !(5.0..=80.).contains(&line.height)
            || line.width > line.height * 7.
        {
            continue;
        }
        let a = Area::line(line);
        for (j, other) in lines.iter().enumerate() {
            let b = Area::line(other);
            let em = a.height().max(b.height());
            if used[j]
                || b.t < a.b
                || b.t - a.b > em * 1.65
                || em > 80.
                || b.height().min(a.height()) < em * 0.5
                || other.width > em * 7.
                || ((a.l + a.r) - (b.l + b.r)).abs() > em * 2.5
                || !short(&other.text)
            {
                continue;
            }
            attempts += 1;
            if attempts > 48 {
                return;
            }
            if !raster.rule(a, b, em as usize) {
                continue;
            }
            let mut area = raster.extent(a.union(b), em as usize);
            let mut members = vec![i, j];
            for (k, row) in lines.iter().enumerate() {
                if k == i || k == j {
                    continue;
                }
                let c = Area::line(row);
                if c.b <= area.t || c.t >= area.b || c.r <= area.l || c.l >= area.r {
                    continue;
                }
                if !used[k]
                    && (short(&row.text) || super::math(&row.text))
                    && !row.text.contains("://")
                    && c.t >= area.t - em * 0.3
                    && c.b <= area.b + em * 0.3
                    && c.l >= area.l - em
                    && c.r <= area.r + em
                {
                    members.push(k);
                    area = area.union(c);
                } else if c.r <= a.l.min(b.l) {
                    area.l = area.l.max(c.r);
                } else if c.l >= a.r.max(b.r) {
                    area.r = area.r.min(c.l);
                } else {
                    members.clear();
                    break;
                }
            }
            if members.is_empty() {
                continue;
            }
            members.sort_unstable();
            let text = members
                .iter()
                .map(|&k| lines[k].text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let row = members[0];
            let pos = runs
                .iter()
                .position(|r| r.row == row)
                .expect("visible OCR line");
            runs.retain(|r| !members.contains(&r.row));
            runs.insert(
                pos,
                Run {
                    row,
                    sources: members.iter().fold(0u128, |mask, &k| mask | (1 << k)),
                    text,
                    area,
                    kind: Kind::Display,
                    start: 0,
                },
            );
            for k in members {
                used[k] = true;
            }
            break;
        }
    }
}
