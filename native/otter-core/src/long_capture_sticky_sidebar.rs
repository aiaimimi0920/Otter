//! A docked text column is a single object, not a collection of floating glyphs.
//! Require a flat separator, distributed ink and disagreement with page motion.
use super::{check, AtomicBool, Error, Frame, StickyBands, StickyMask};
use crate::long_capture::SpatialFrame;

#[path = "long_capture_sidebar_anchor.rs"]
mod anchor;
#[path = "long_capture_sidebar_lines.rs"]
mod lines;
#[path = "long_capture_sidebar_markers.rs"]
mod markers;
#[path = "long_capture_sidebar_motion.rs"]
mod motion;
#[path = "long_capture_sidebar_tail.rs"]
mod tail;
pub(crate) use motion::crossing;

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
    anchored: bool,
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
pub(crate) fn gutters(a: &Frame, b: &Frame, header: u32) -> [Option<Column>; 2] {
    let (w, h) = a.dimensions();
    if w < 160 || h < 96 {
        return [None; 2];
    }
    let right = super::rail::track_start(a, b).unwrap_or(w);
    // On a short crop the search bar can bridge the entire separator.
    let top = (h / 8).max(header.min(h / 3));
    let span = h - h / 8 - top;
    [false, true].map(|left| {
        let mut start = None;
        let mut gaps = Vec::new();
        let min_width = (w / 64).max(6);
        for u in (w * 9 / 20..w * 9 / 10).step_by(w.div_ceil(384) as usize) {
            let x = if left { w - 1 - u } else { u };
            let bg = pixel(a, x, h / 2);
            let mut bad = 0;
            // A sparse regular grid can land between every pair of link
            // baselines and mistake the middle of the list for a gutter.
            let samples = h.min(127);
            for j in 0..samples {
                let y = top + (2 * j + 1) * span / (2 * samples);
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
            if u - first >= min_width {
                let mid = (u + first) / 2;
                let (lo, hi) = if left { (0, w - mid) } else { (mid, right) };
                if gaps.last().is_some_and(|&(start, _, _)| start == first) {
                    gaps.pop();
                }
                gaps.push((first, u - first, Column { lo, hi, bg }));
            }
        }
        // Wide layouts can have more whitespace *after* the list than
        // between it and the article. A corner action is not a text column.
        gaps.sort_unstable_by_key(|&(_, width, _)| std::cmp::Reverse(width));
        gaps.into_iter().take(3).map(|(_, _, c)| c).find(|c| {
            let mut bands = 0u16;
            for j in 0..96 {
                let y = top + j * span / 96;
                let ink = (c.lo..c.hi)
                    .step_by((c.hi - c.lo).div_ceil(64) as usize)
                    .filter(|&x| diff(pixel(b, x, y), c.bg) > 18)
                    .take(3)
                    .count();
                if ink >= 3 {
                    bands |= 1 << (j / 12);
                }
                if bands.count_ones() >= 3 {
                    return true;
                }
            }
            false
        })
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
            && conflict * 10 >= ink
            && bands.count_ones() >= 6
            && max.saturating_sub(min) * 3 > self.hi - self.lo
            && (moving * 12 <= ink || (dy.unsigned_abs() > 2 && self.repainted(a, b, dy)))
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
        // Registration requires a unique article vote and strict supporting
        // rows. A fuzzy text match alone may only relocate an established dock.
        Ok(self
            .dock_shift(a, b, dy, true, cancel)?
            .filter(|&s| s != dy))
    }

    // Compare error to ink, not to the entire row: two mostly empty lines
    // with different words must not match. Ignore minor rasterizer noise.
    fn ink_score(self, a: &[u8], b: &[u8], step: usize, strict: bool) -> usize {
        if a == b {
            return 2;
        }
        let (mut error, mut ink) = (0u32, 0u32);
        for (p, q) in a.chunks_exact(4).zip(b.chunks_exact(4)).step_by(step) {
            let (p, q) = ([p[0], p[1], p[2]], [q[0], q[1], q[2]]);
            error += u32::from(diff(p, q).saturating_sub(5));
            if strict && error > 0 {
                return 0;
            }
            ink += u32::from(diff(p, self.bg)) + u32::from(diff(q, self.bg));
        }
        if error == 0 {
            2
        } else {
            usize::from(error * 10 < ink * 3)
        }
    }

    fn dock_shift(
        self,
        a: &Frame,
        b: &Frame,
        dy: i64,
        strict: bool,
        cancel: &AtomicBool,
    ) -> Result<Option<i64>, Error> {
        // Compare towards the docked frame in either direction. The toolbar
        // above and a floating help button at the outside edge do not scroll.
        let (a, b) = if dy > 0 { (a, b) } else { (b, a) };
        let h = a.height;
        let margin = (self.hi - self.lo) / 5;
        let core = if self.lo == 0 {
            Self { lo: margin, ..self }
        } else {
            Self {
                hi: self.hi - margin,
                ..self
            }
        };
        let step = (core.hi - core.lo).div_ceil(56) as usize;
        let mut rows = Vec::new();
        for i in 0..96 {
            let y = (2 * i + 1) * h / 192;
            let row = core.row(b, y);
            if row
                .chunks_exact(4)
                .step_by(step)
                .filter(|p| diff([p[0], p[1], p[2]], self.bg) > 24)
                .take(4)
                .count()
                >= 4
                && self.ink_score(core.row(a, y), row, step, false) == 0
            {
                rows.push(y);
            }
        }
        if rows.len() < 6 {
            return Ok(None);
        }
        let (mut best, mut next, mut found) = (0, 0, None);
        for d in 1..=dy.unsigned_abs().min(u64::from(h - 1)) as u32 {
            check(cancel)?;
            let (mut hits, mut misses, mut score) = (0, 0, 0);
            for &y in &rows {
                if y + d >= h {
                    break;
                }
                let weight = self.ink_score(core.row(a, y + d), core.row(b, y), step, strict);
                if weight != 0 {
                    score += weight;
                    hits += 1;
                } else {
                    misses += 1;
                    if misses * 2 > rows.len() {
                        break;
                    }
                }
            }
            if score > best {
                next = best;
                best = score;
                // A few baselines can move by one pixel on a fractional scroll.
                // Demand extra support when relying on repainted, not exact rows.
                found = (hits >= 6 && score >= 8 && hits >= misses)
                    .then_some(i64::from(d) * dy.signum());
            } else {
                next = next.max(score);
            }
        }
        Ok(found.filter(|_| next * 4 < best * 3))
    }
}

impl Sidebar {
    // Do not lay a translucent toolbar shadow over the last moving link.
    // If the list starts inside the guard itself, keep its glyphs intact.
    fn projection_bounds(self, src: &Frame, witness: &Frame, view: &StickyMask) -> StickyBands {
        let mut bands = view.bands;
        let body = view.body_rows(src.height, false, false);
        let fixed_ink = |y| {
            let mut ink = false;
            let a = self.column.row(src, y).chunks_exact(4);
            let b = self.column.row(witness, y).chunks_exact(4);
            for (p, q) in a.zip(b) {
                let color = [p[0], p[1], p[2]];
                if diff(color, [q[0], q[1], q[2]]) > 8 {
                    return false;
                }
                ink |= diff(color, self.column.bg) >= 24;
            }
            ink
        };
        if !(bands.top..body.start).any(fixed_ink) {
            bands.top = body.start;
        }
        if !(body.end..src.height - bands.bottom).any(fixed_ink) {
            bands.bottom = src.height - body.end;
        }
        bands
    }

    // The list's real location becomes known only on release during upward
    // travel. Keep its old placement unless the moving list proves the shift.
    pub fn on_release(
        self,
        frames: &[SpatialFrame],
        cancel: &AtomicBool,
    ) -> Result<Option<Self>, Error> {
        let last = frames.len() - 1;
        let (a, b) = (&frames[last - 1], &frames[last]);
        if self.anchored || a.x != b.x || b.y >= a.y {
            return Ok(None);
        }
        Ok(self
            .column
            .dock_shift(&a.frame, &b.frame, b.y - a.y, false, cancel)?
            .map(|shift| Self {
                origin: b.y - shift,
                source: last - 1,
                anchored: true,
                ..self
            }))
    }
}

// A verified dock supplies the entire visible list, including rows which
// were partly obscured or rasterized differently before the list stopped.
// Keep the original moving content above it and never project across a pan.
pub(crate) struct Layout<'a> {
    frames: &'a [SpatialFrame],
    mask: &'a StickyMask,
    projected: Vec<Option<(Sidebar, StickyBands)>>,
    expanded: Vec<Option<(Sidebar, StickyBands)>>,
    repeats: Vec<Option<lines::Repeat>>,
    markers: Vec<Option<lines::Repeat>>,
    tails: Vec<Option<tail::Tail>>,
}

impl<'a> Layout<'a> {
    pub fn new(
        frames: &'a [SpatialFrame],
        mask: &'a StickyMask,
        cancel: &AtomicBool,
    ) -> Result<Self, Error> {
        let mut projected = Vec::new();
        for (i, side) in mask.sidebars.iter().take(frames.len()).enumerate() {
            let Some(side) = side.filter(|s| s.anchored && s.source == i) else {
                continue;
            };
            // On release the source is the last frame of the fixed run;
            // on docking it is the first. Only a neighbour in that run can
            // distinguish fixed ink from content visible through a shadow.
            let Some(j) = [i + 1, i.wrapping_sub(1)]
                .into_iter()
                .find(|&j| j < frames.len() && mask.sidebars.get(j) == Some(&Some(side)))
            else {
                // A lone crossing can supply new rows, but cannot replace
                // earlier links with an unconfirmed header or its shadow.
                continue;
            };
            let bounds =
                side.projection_bounds(&frames[i].frame, &frames[j].frame, mask.geometry(i));
            projected.resize(frames.len(), None);
            let mut assign = |j: usize| {
                if frames[j].x != frames[i].x
                    || !std::ptr::eq(mask.geometry(i), mask.geometry(j))
                    || mask.sidebars.get(j).is_some_and(Option::is_some)
                {
                    return false;
                }
                projected[j].get_or_insert((side, bounds));
                true
            };
            for j in (0..i).rev() {
                if !assign(j) {
                    break;
                }
            }
            for j in i + 1..frames.len() {
                if !assign(j) {
                    break;
                }
            }
        }
        let expanded = anchor::recover(frames, mask, cancel)?;
        let mut repeats = anchor::repeats(frames, mask, &expanded, cancel)?;
        let tails = tail::collect(frames, mask, &mut repeats, cancel)?;
        let mut layout = Self {
            frames,
            mask,
            projected,
            repeats,
            markers: Vec::new(),
            tails,
            expanded,
        };
        layout.markers = markers::collect(&layout, cancel)?;
        Ok(layout)
    }

    pub fn column(&self, index: usize, gy: i64) -> Option<Column> {
        if let Some(repeat) = self.repeat(index, gy) {
            return repeat.at(gy);
        }
        self.expanded
            .get(index)
            .copied()
            .flatten()
            .map(|a| a.0)
            .or_else(|| self.mask.sidebars.get(index).copied().flatten())
            .map(|s| s.column)
    }

    // None means ordinary page pixels. A column without a sample is a
    // repeated dock: defer its background until real samples have won.
    pub fn row(&self, index: usize, gy: i64) -> Option<(Column, Option<&'a [u8]>)> {
        if let Some(repeat) = self.repeat(index, gy) {
            return repeat.at(gy).map(|col| (col, None));
        }
        let fixed = self.mask.sidebars.get(index).copied().flatten();
        let expanded = self.expanded.get(index).copied().flatten();
        let (side, bands) = if let Some((side, bounds)) = expanded {
            if gy < side.origin + i64::from(bounds.top) {
                return None;
            }
            (side, bounds)
        } else if let Some(side) = fixed {
            (side, self.mask.geometry(side.source).bands)
        } else {
            self.projected.get(index).copied().flatten()?
        };
        let src = &self.frames.get(side.source)?.frame;
        let y = gy - side.origin;
        if let Some(Some(tail)) = self.tails.get(side.source) {
            if let Some(row) = tail.row(self.frames, y) {
                return Some((side.column, Some(row)));
            }
        }
        if (expanded.is_some() || index == side.source || fixed.is_none())
            && y >= i64::from(bands.top)
            && y < i64::from(src.height.saturating_sub(bands.bottom))
        {
            let start = y as usize * src.width as usize * 4;
            return Some((
                side.column,
                Some(&src.bytes()[start..start + src.width as usize * 4]),
            ));
        }
        expanded.map(|(s, _)| s).or(fixed).map(|s| (s.column, None))
    }
}

pub(crate) fn detect(
    frames: &[SpatialFrame],
    steps: usize,
    prior: Option<Sidebar>,
    header: u32,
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
        return Ok((side.column.fixed(&a.frame, &b.frame, dy)
            || side.column.oscillates(frames, steps))
        .then_some(side));
    }
    for column in gutters(&a.frame, &b.frame, header).into_iter().flatten() {
        check(cancel)?;
        let oscillates = !column.fixed(&a.frame, &b.frame, dy);
        if oscillates && !column.oscillates(frames, steps) {
            continue;
        }
        // A byte-identical column can be recognized from one pair. A small
        // redraw needs an additional independent witness before filling gaps.
        let exact = column.aligned(&a.frame, &b.frame, 0, cancel)?;
        let mut source = last - 1;
        if oscillates {
            source -= 1;
        } else if !exact {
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
        let mut anchored = false;
        if source > last - steps {
            let before = &frames[source - 1];
            let first = &frames[source];
            if before.x == first.x && first.y > before.y {
                if let Some(delta) = column.dock_shift(
                    &before.frame,
                    &first.frame,
                    first.y - before.y,
                    false,
                    cancel,
                )? {
                    origin = before.y + delta;
                    anchored = true;
                }
            }
        }
        return Ok(Some(Sidebar {
            column,
            source,
            origin,
            anchored,
        }));
    }
    Ok(None)
}
