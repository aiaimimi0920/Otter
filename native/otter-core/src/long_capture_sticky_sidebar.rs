//! A docked text column is a single object, not a collection of floating glyphs.
//! Require a flat separator, distributed ink and disagreement with page motion.
use super::{check, AtomicBool, Error, Frame};
use crate::long_capture::SpatialFrame;

type Color = [u8; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Column {
    pub lo: u32,
    pub hi: u32,
    pub bg: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sidebar {
    pub column: Column,
    pub source: usize,
    origin: i64,
}

fn pixel(f: &Frame, x: u32, y: u32) -> Color {
    let i = ((y * f.width + x) * 4) as usize;
    f.bytes()[i..i + 3].try_into().unwrap()
}

fn diff(a: Color, b: Color) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

// Look for a vertical gutter on either side. A faint divider or a toolbar
// crossing it is allowed, but not a sliding space between individual words.
pub(crate) fn gutters(a: &Frame, b: &Frame) -> [Option<Column>; 2] {
    let (w, h) = a.dimensions();
    if w < 160 || h < 96 {
        return [None; 2];
    }
    [false, true].map(|left| {
        let mut start = None;
        let mut best = None;
        let mut widest = (w / 64).max(6);
        for u in (w * 11 / 20..w * 9 / 10).step_by(w.div_ceil(384) as usize) {
            let x = if left { w - 1 - u } else { u };
            let bg = pixel(a, x, h / 2);
            let mut bad = 0;
            for j in 0..48 {
                let y = ((2 * j + 1) * h) / 96;
                if diff(pixel(a, x, y), bg) > 4 || diff(pixel(b, x, y), bg) > 4 {
                    bad += 1;
                    if bad > 3 {
                        break;
                    }
                }
            }
            if bad > 3 {
                start = None;
                continue;
            }
            let first = *start.get_or_insert(u);
            if u - first >= widest {
                widest = u - first;
                let mid = (u + first) / 2;
                let (lo, hi) = if left { (0, w - mid) } else { (mid, w) };
                best = Some(Column { lo, hi, bg });
            }
        }
        best
    })
}

impl Column {
    pub fn contains(self, x: u32) -> bool {
        (self.lo..self.hi).contains(&x)
    }

    fn row(self, f: &Frame, y: u32) -> &[u8] {
        let begin = ((y * f.width + self.lo) * 4) as usize;
        &f.bytes()[begin..begin + ((self.hi - self.lo) * 4) as usize]
    }

    // Compare whole RGB(A) runs, not sparse samples: we may skip the expensive
    // floating-control pass only if *every* remaining document pixel agrees.
    fn aligned(self, a: &Frame, b: &Frame, dy: i64, cancel: &AtomicBool) -> Result<bool, Error> {
        if dy.unsigned_abs() >= u64::from(a.height) {
            return Ok(false);
        }
        for i in 0..a.height - dy.unsigned_abs() as u32 {
            check(cancel)?;
            if self.row(a, i + dy.max(0) as u32) != self.row(b, i + (-dy).max(0) as u32) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub fn body_aligned(
        self,
        a: &Frame,
        b: &Frame,
        dy: i64,
        cancel: &AtomicBool,
    ) -> Result<bool, Error> {
        let body = if self.lo == 0 {
            Self {
                lo: self.hi,
                hi: a.width,
                ..self
            }
        } else {
            Self {
                lo: 0,
                hi: self.lo,
                ..self
            }
        };
        body.aligned(a, b, dy, cancel)
    }

    // A full-height run of ink on flat paper is essential. A solid panel,
    // progress bar, isolated badge or scrolling sidebar must not qualify.
    fn fixed(self, a: &Frame, b: &Frame, dy: i64) -> bool {
        let h = a.height;
        let mut bands = 0u16;
        let (mut count, mut ink, mut moving, mut conflict) = (0, 0, 0, 0);
        let (mut min, mut max) = (self.hi, self.lo);
        for y in (0..h).step_by(h.div_ceil(192) as usize) {
            let shifted = i64::from(y) + dy;
            for x in (self.lo..self.hi).step_by((self.hi - self.lo).div_ceil(96) as usize) {
                count += 1;
                let p = pixel(b, x, y);
                if diff(pixel(a, x, y), p) > 6 {
                    moving += 1;
                    continue;
                }
                if diff(p, self.bg) < 14 {
                    continue;
                }
                ink += 1;
                min = min.min(x);
                max = max.max(x);
                bands |= 1 << (y * 12 / h);
                if (0..i64::from(h)).contains(&shifted) && diff(pixel(a, x, shifted as u32), p) > 14
                {
                    conflict += 1;
                }
            }
        }
        ink >= 40
            && ink * 3 < count
            && moving * 12 <= ink
            && conflict * 10 >= ink
            && bands.count_ones() >= 6
            && max.saturating_sub(min) * 3 > self.hi - self.lo
    }

    // Docking can occur *between* two wheel samples. Find how far the column
    // actually travelled, rather than splicing two halves of a line at page dy.
    pub fn partial_shift(
        self,
        a: &Frame,
        b: &Frame,
        dy: i64,
        cancel: &AtomicBool,
    ) -> Result<Option<i64>, Error> {
        let h = a.height;
        let mut rows = Vec::new();
        for i in 0..96 {
            let y = (2 * i + 1) * h / 192;
            let row = self.row(b, y);
            if row
                .chunks_exact(4)
                .filter(|p| diff([p[0], p[1], p[2]], self.bg) > 14)
                .take(6)
                .count()
                >= 6
            {
                rows.push(y);
            }
        }
        let mut found = None;
        for d in 1..dy.unsigned_abs().min(u64::from(h)) as i64 {
            check(cancel)?;
            let shift = d * dy.signum();
            let (mut hits, mut misses) = (0, 0);
            for &y in &rows {
                let v = i64::from(y) + shift;
                if !(0..i64::from(h)).contains(&v) {
                    continue;
                }
                if self.row(a, v as u32) == self.row(b, y) {
                    hits += 1;
                } else {
                    misses += 1;
                    if misses > 3 {
                        break;
                    }
                }
            }
            if hits >= 6 && misses <= 3 {
                if found.is_some() {
                    return Ok(None);
                }
                found = Some(shift);
            }
        }
        Ok(found)
    }
}

impl Sidebar {
    // Only the first exposure contributes the docked object. Further exposed
    // strips receive the verified gutter color *after* genuine content wins.
    pub fn retained_row(self, frames: &[SpatialFrame], index: usize, gy: i64) -> Option<u32> {
        let y = u32::try_from(gy - self.origin).ok()?;
        (index == self.source && y < frames[index].frame.height).then_some(y)
    }
}

pub(crate) fn detect(
    frames: &[SpatialFrame],
    steps: usize,
    prior: Option<Sidebar>,
    cancel: &AtomicBool,
) -> Result<Option<Sidebar>, Error> {
    let last = frames.len() - 1;
    let (a, b) = (&frames[last - 1], &frames[last]);
    let dy = b.y - a.y;
    if steps == 0 || dy == 0 || a.x != b.x {
        return Ok(None);
    }
    if let Some(side) = prior {
        // A different panel must establish a new source. Never claim the
        // previous frame as the retained copy of two unrelated columns.
        return Ok(side.column.fixed(&a.frame, &b.frame, dy).then_some(side));
    }
    for column in gutters(&a.frame, &b.frame).into_iter().flatten() {
        check(cancel)?;
        if !column.fixed(&a.frame, &b.frame, dy) {
            continue;
        }
        // A byte-identical column can be recognized from one pair. A small
        // redraw needs an additional independent witness before filling gaps.
        let exact = column.aligned(&a.frame, &b.frame, 0, cancel)?;
        let mut source = last - 1;
        if !exact {
            if steps < 2 {
                continue;
            }
            let before = &frames[last - 2];
            if before.x != a.x
                || before.y == a.y
                || !column.fixed(&before.frame, &a.frame, a.y - before.y)
            {
                continue;
            }
            source -= 1;
        }
        let mut origin = frames[source].y;
        if source > last - steps {
            let before = &frames[source - 1];
            let first = &frames[source];
            if before.x == first.x {
                if let Some(delta) =
                    column.partial_shift(&before.frame, &first.frame, first.y - before.y, cancel)?
                {
                    origin = before.y + delta;
                }
            }
        }
        return Ok(Some(Sidebar {
            column,
            source,
            origin,
        }));
    }
    Ok(None)
}
