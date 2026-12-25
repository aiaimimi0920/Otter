//! Recover the offset of a sparse repaint when the label signatures have
//! disappeared. Only match isolated strokes against an already docked list.
use super::{check, diff, lines::Repeat, AtomicBool, Column, Error, Layout, Sidebar, SpatialFrame};
use std::ops::Range;

impl Layout<'_> {
    pub(super) fn repeat(&self, index: usize, gy: i64) -> Option<&Repeat> {
        self.markers
            .get(index)
            .and_then(Option::as_ref)
            .filter(|m| m.at(gy).is_some())
            .or_else(|| self.repeats.get(index)?.as_ref())
    }
}

// A probe is only a cheap rejection test. A match still has to account for
// every stroke at one offset, including those cut by a repaint boundary.
struct Mark {
    rows: Range<u32>,
    left: usize,
    right: usize,
    probe: (u32, usize),
}

fn color(row: &[u8], x: usize) -> [u8; 3] {
    row[x * 4..x * 4 + 3].try_into().unwrap()
}

fn isolated(
    sample: &SpatialFrame,
    column: Column,
    rows: Range<u32>,
    cancel: &AtomicBool,
) -> Result<Vec<Mark>, Error> {
    let mut marks = Vec::new();
    let mut y = rows.start;
    let width = (column.hi - column.lo) as usize;
    while y < rows.end {
        let start = y;
        let (mut left, mut right, mut count) = (width, 0, 0);
        let mut probe = (0, 0);
        while y < rows.end {
            check(cancel)?;
            let row = &column.row(&sample.frame, y);
            let ink = |&x: &usize| color(row, x) != column.bg;
            let Some(lo) = (0..width).find(ink) else {
                break;
            };
            let hi = (lo..width).rfind(ink).unwrap() + 1;
            left = left.min(lo);
            right = right.max(hi);
            if right - left <= 48 {
                for x in lo..hi {
                    if diff(color(row, x), column.bg) >= 24 {
                        if count == 0 {
                            probe = (y, x);
                        }
                        count += 1;
                    }
                }
            }
            y += 1;
        }
        // Dense or noisy panels are not a sparse repaint. Bound both the
        // candidate count and the work per exact comparison in live preview.
        if (2..=64).contains(&(y - start))
            && count >= 12
            && left < width / 2
            && right - left <= 48
            && right + 8 < width
        {
            marks.push(Mark {
                rows: start..y,
                left,
                right,
                probe,
            });
            if marks.len() == 32 {
                break;
            }
        }
        y += 1;
    }
    Ok(marks)
}

fn matches<'a>(
    mark: &Mark,
    sample: &SpatialFrame,
    column: Column,
    delta: i64,
    reference: &impl Fn(i64) -> Option<std::borrow::Cow<'a, [u8]>>,
) -> bool {
    let mut label = 0;
    let mut gap = [true; 3];
    for y in mark.rows.clone() {
        let Some(ref old) = reference(i64::from(y) + delta) else {
            return false;
        };
        let row = &column.row(&sample.frame, y);
        for x in mark.left..mark.right {
            let c = color(row, x);
            if diff(c, column.bg) > 8 && diff(c, color(old, x)) > 8 {
                return false;
            }
        }
        // Require a separate label on the retained row, not just two similar
        // isolated icons or a narrow vertical document border.
        for (i, clear) in gap.iter_mut().enumerate() {
            *clear &= diff(color(old, mark.right + i), column.bg) <= 8;
        }
        if gap.iter().any(|&clear| clear) {
            label += (mark.right + 3..(mark.right + 96).min(old.len() / 4))
                .filter(|&x| diff(color(old, x), column.bg) >= 24)
                .take(8)
                .count();
        }
    }
    label >= 12 && gap.iter().any(|&clear| clear)
}

struct Hit {
    index: usize,
    offset: i64,
    rows: Range<i64>,
    left: usize,
    right: usize,
}

fn find(
    layout: &Layout<'_>,
    index: usize,
    side: Sidebar,
    cancel: &AtomicBool,
) -> Result<Vec<Hit>, Error> {
    let f = &layout.frames[index];
    let c = side.column;
    let src = &layout.frames[side.source].frame;
    let bounds = layout.mask.geometry(index).bands;
    let marks = isolated(
        f,
        c,
        bounds.top..f.frame.height.saturating_sub(bounds.bottom),
        cancel,
    )?;
    let tail = layout.tails.get(side.source).copied().flatten();
    let reference = |y: i64| {
        if y < 0 {
            None
        } else if y < i64::from(src.height) {
            Some(c.row(src, y as u32))
        } else {
            let (f, ly) = tail?.row(layout.frames, y)?;
            Some(c.row(f, ly))
        }
    };
    let mut hits = Vec::new();
    for mark in &marks {
        let rows = f.y + i64::from(mark.rows.start)..f.y + i64::from(mark.rows.end);
        let (y, x) = mark.probe;
        let probe = color(&c.row(&f.frame, y), x);
        let mut row = i64::from(layout.mask.geometry(side.source).bands.top);
        let mut attempts = 0;
        while let Some(ref old) = reference(row) {
            check(cancel)?;
            let delta = row - i64::from(y);
            // Only suppress a later copy, never the original list itself.
            if side.origin + delta + 3 >= f.y {
                break;
            }
            if diff(color(old, x), probe) <= 8 {
                attempts += 1;
                if attempts > 128 {
                    break;
                }
                if matches(mark, f, c, delta, &reference) {
                    if hits.len() == 64 {
                        return Ok(Vec::new());
                    }
                    hits.push(Hit {
                        index,
                        offset: f.y - delta,
                        rows: rows.clone(),
                        left: mark.left,
                        right: mark.right,
                    });
                }
            }
            row += 1;
        }
    }
    Ok(hits)
}

// A crop boundary can split the evidence across two exposures. Compare in
// document coordinates; seeing the same glyph twice is not a second vote.
fn confirm(
    layout: &Layout<'_>,
    side: Sidebar,
    hits: &mut [Hit],
    result: &mut Vec<Option<Repeat>>,
    cancel: &AtomicBool,
) -> Result<(), Error> {
    hits.sort_unstable_by_key(|h| (h.offset, h.rows.start));
    for group in hits.chunk_by(|a, b| a.offset == b.offset) {
        check(cancel)?;
        let first = group.first().unwrap();
        let last = group.last().unwrap();
        for m in group {
            let aligned = |n: &Hit| {
                let slack = ((n.right - n.left).max(m.right - m.left) / 3).max(3);
                let separation = m.rows.start.max(n.rows.start) - m.rows.end.min(n.rows.end);
                m.left.abs_diff(n.left) <= slack
                    && separation >= 8
                    && m.rows.start.abs_diff(n.rows.start) >= 16
            };
            if !(aligned(first) || aligned(last))
                || !m.rows.clone().all(|gy| layout.row(m.index, gy).is_none())
            {
                continue;
            }
            if result.len() <= m.index {
                result.resize_with(m.index + 1, || None);
            }
            let col = side.column;
            let lo = col.lo + m.left as u32;
            let hi = col.lo + m.right as u32;
            let repeat = result[m.index].get_or_insert_with(|| Repeat {
                column: Column { lo, hi, ..col },
                source: None,
                rows: Vec::new(),
            });
            repeat.column.lo = repeat.column.lo.min(lo);
            repeat.column.hi = repeat.column.hi.max(hi);
            repeat.rows.push(m.rows.clone());
        }
    }
    Ok(())
}

pub(super) fn collect(
    layout: &Layout<'_>,
    cancel: &AtomicBool,
) -> Result<Vec<Option<Repeat>>, Error> {
    let mut result = Vec::new();
    if layout.mask.sidebars.is_empty() {
        return Ok(result);
    }
    let at = |i| layout.mask.sidebars.get(i).copied().flatten();
    let dock = |i: usize| {
        let s = at(i)?;
        (s.anchored || at(i + 1) == Some(s) || at(i.wrapping_sub(1)) == Some(s))
            .then(|| layout.expanded.get(i).copied().flatten().map_or(s, |a| a.0))
    };
    let mut begin = 0;
    while begin < layout.frames.len() {
        if at(begin).is_some() {
            begin += 1;
            continue;
        }
        // Do not carry a vote across a lateral turn or another fixed panel.
        let x = layout.frames[begin].x;
        let mut end = begin + 1;
        while end < layout.frames.len() && layout.frames[end].x == x && at(end).is_none() {
            end += 1;
        }
        let same_column = |side: &Sidebar| layout.frames[side.source].x == x;
        if let Some(side) = dock(begin.wrapping_sub(1))
            .filter(same_column)
            .or_else(|| dock(end).filter(same_column))
        {
            let mut hits = Vec::new();
            for i in begin..end {
                if layout.frames[i].y > side.origin
                    && layout.expanded.get(i).copied().flatten().is_none()
                {
                    hits.extend(find(layout, i, side, cancel)?);
                }
            }
            confirm(layout, side, &mut hits, &mut result, cancel)?;
        }
        begin = end;
    }
    for repeat in result.iter_mut().flatten() {
        repeat.rows.sort_unstable_by_key(|r| r.start);
        repeat.rows.dedup();
    }
    Ok(result)
}
