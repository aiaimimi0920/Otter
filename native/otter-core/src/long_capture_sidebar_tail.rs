//! A physical pan can reveal the rest of the last clipped link. Only extend
//! an established dock through the same line rhythm and leading margin.
use super::{
    check, diff,
    lines::{ink, Repeat},
    AtomicBool, Color, Column, Error, Frame, SpatialFrame, StickyMask,
};
use std::ops::Range;

#[path = "long_capture_sidebar_revisit.rs"]
mod revisit;

#[derive(Clone, Copy)]
pub(super) struct Tail {
    base: usize,
    through: usize,
    end: i64,
}

impl Tail {
    pub fn row<'a>(&self, frames: &'a [SpatialFrame], y: i64) -> Option<(&'a Frame, u32)> {
        let f = &frames[self.base].frame;
        if !(i64::from(f.height)..self.end).contains(&y) {
            return None;
        }
        Some(self.locate(frames, y))
    }

    // The pan chain is strictly increasing. Read each scanline from the first
    // exposure that actually covered it; never allocate a second tall bitmap.
    fn locate<'a>(&self, frames: &'a [SpatialFrame], y: i64) -> (&'a Frame, u32) {
        let chain = &frames[self.base..=self.through];
        let world = chain[0].y + y;
        let i = chain.partition_point(|f| f.y + i64::from(f.frame.height) <= world);
        (&chain[i].frame, (world - chain[i].y) as u32)
    }
}

struct Line {
    rows: Range<u32>,
    indent: u32,
    color: Color,
    label: Color,
}

fn next_line(
    column: Column,
    frames: &[SpatialFrame],
    tail: Tail,
    y: &mut u32,
    cancel: &AtomicBool,
) -> Result<Option<Line>, Error> {
    let mut indent = u32::MAX;
    let mut start = None;
    while i64::from(*y) < tail.end {
        check(cancel)?;
        let (f, local) = tail.locate(frames, i64::from(*y));
        if let Some(x) = ink(column, f, local) {
            start.get_or_insert(*y);
            indent = indent.min(x);
        } else if start.is_some() {
            break;
        }
        *y += 1;
    }
    let Some(s) = start else { return Ok(None) };
    // Use the line's left edge, not the first ink on each scanline: a tall
    // badge can be the only visible ink above or below the link itself.
    let (mut color, mut label) = (column.bg, column.bg);
    for row in s..*y {
        check(cancel)?;
        let (f, local) = tail.locate(frames, i64::from(row));
        for (x, p) in column
            .row(f, local)
            .chunks_exact(4)
            .skip(indent as usize)
            .take(80)
            .enumerate()
        {
            let c = [p[0], p[1], p[2]];
            let target = if x < 16 { &mut color } else { &mut label };
            if diff(c, column.bg) > diff(*target, column.bg) {
                *target = c;
            }
        }
    }
    Ok(Some(Line {
        rows: s..*y,
        indent,
        color,
        label,
    }))
}

// When the cut falls in blank paper, a single new line could be a footer.
// Require two complete continuations and the same ink, indent and cadence.
fn continuation(
    column: Column,
    frames: &[SpatialFrame],
    tail: Tail,
    cut: u32,
    cancel: &AtomicBool,
) -> Result<Option<u32>, Error> {
    let mut previous = std::collections::VecDeque::with_capacity(4);
    let mut y = 0;
    while let Some(line) = next_line(column, frames, tail, &mut y, cancel)? {
        if previous.len() == 4 {
            previous.pop_front();
        }
        previous.push_back(line);
        if y > cut {
            break;
        }
    }
    if previous.len() != 4 || y <= cut {
        return Ok(None);
    }
    let mut last = previous.pop_back().unwrap();
    let first = &previous[1];
    let pitch = (previous[2].rows.start - previous[0].rows.start) / 2;
    let height = first.rows.end - first.rows.start;
    let similar = |new: &Line| {
        let size = new.rows.end - new.rows.start;
        // Ranked links can change marker color while keeping the same label ink.
        new.indent.abs_diff(first.indent) <= (height / 3).max(2)
            && (diff(new.color, first.color) <= 24
                || (diff(first.label, column.bg) >= 48 && diff(new.label, first.label) <= 24))
            && (height.abs_diff(size) <= (height / 3).max(2)
                || (i64::from(new.rows.end) == tail.end && size < height))
    };
    let matches = |old: &Line, new: &Line| {
        (new.rows.start - old.rows.start).abs_diff(pitch) <= (pitch / 12).max(2) && similar(new)
    };
    if height < 4
        || pitch < height + 3
        || !similar(&previous[0])
        || !matches(&previous[0], first)
        || !matches(first, &previous[2])
        || !matches(&previous[2], &last)
    {
        return Ok(None);
    }
    let clipped = last.rows.start < cut;
    let mut extra = 0;
    while let Some(line) = next_line(column, frames, tail, &mut y, cancel)? {
        if !matches(&last, &line) {
            break;
        }
        extra += 1;
        last = line;
    }
    Ok((clipped || (extra > 0 && i64::from(last.rows.end) < tail.end)).then_some(last.rows.end))
}

pub(super) fn collect(
    frames: &[SpatialFrame],
    mask: &StickyMask,
    repeats: &mut [Option<Repeat>],
    cancel: &AtomicBool,
) -> Result<Vec<Option<Tail>>, Error> {
    let mut tails: Vec<Option<Tail>> = Vec::new();
    for (j, side) in mask.sidebars.iter().enumerate().take(frames.len()) {
        let Some(side) = *side else {
            continue;
        };
        let old = &frames[j];
        let h = i64::from(old.frame.height);
        let source = repeats[j]
            .as_ref()
            .and_then(|r| r.source)
            .unwrap_or(side.source);
        if j == 0
            || mask.sidebars[j - 1] != Some(side)
            || mask.geometry(j).bands.bottom != 0
            || old.y < frames[source].y + h
        {
            continue;
        }
        // A split run can only extend the original if the splice itself is
        // identical. A few matching rows higher up don't prove continuity.
        if source != side.source
            && !(old.frame.height.saturating_sub(8)..old.frame.height).all(|y| {
                side.column.row(&old.frame, y) == side.column.row(&frames[source].frame, y)
            })
        {
            continue;
        }
        let mut tail = Tail {
            base: j,
            through: j,
            end: h,
        };
        for i in j + 1..frames.len() {
            let pan = &frames[i];
            let prev = &frames[i - 1];
            let step = pan.y - prev.y;
            if std::ptr::eq(mask.geometry(i - 1), mask.geometry(i))
                || pan.x != old.x
                || !(1..h).contains(&step)
                || mask.sidebars.get(i).is_some_and(Option::is_some)
            {
                break;
            }
            // The first step needs a confirmed overlap with the dock. Beyond
            // that, verify consecutive exposures even after it leaves view.
            if pan.y < old.y + h {
                if !repeats[i]
                    .as_ref()
                    .is_some_and(|r| r.column == side.column && r.covers(pan.y..old.y + h))
                {
                    break;
                }
            } else if repeats[i].is_some() {
                break;
            }
            let mut same = true;
            for y in (old.y + h).max(pan.y)..prev.y + h {
                check(cancel)?;
                if side.column.ink_score(
                    &side.column.row(&prev.frame, (y - prev.y) as u32),
                    &side.column.row(&pan.frame, (y - pan.y) as u32),
                    1,
                    true,
                ) == 0
                {
                    same = false;
                    break;
                }
            }
            if !same {
                break;
            }
            tail.through = i;
            tail.end = pan.y - old.y + h;
        }
        if tail.through == j {
            continue;
        }
        let Some(end) = continuation(side.column, frames, tail, h as u32, cancel)? else {
            continue;
        };
        tail.end = i64::from(end);
        // Do not mask a row whose destination falls beyond the fixed run.
        if frames[source].y + tail.end > old.y + h {
            continue;
        }
        tails.resize(frames.len(), None);
        tails[source] = Some(tail);
        for i in j + 1..=tail.through {
            let pan = &frames[i];
            let end = (old.y + tail.end).min(pan.y + h);
            if end > pan.y {
                repeats[i] = Some(Repeat::full(side.column, pan.y..end));
            }
        }
        tail.mask_revisits(frames, mask, side.column, repeats, cancel)?;
    }
    revisit::after_turn(frames, mask, &tails, repeats, cancel)?;
    Ok(tails)
}

impl Tail {
    // The extension was copied to the original dock. A turn ends discovery,
    // not ownership: later physical crops can still see the same extension.
    fn mask_revisits(
        self,
        frames: &[SpatialFrame],
        mask: &StickyMask,
        column: Column,
        repeats: &mut [Option<Repeat>],
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        let old = &frames[self.base];
        for i in self.through + 1..frames.len() {
            if std::ptr::eq(mask.geometry(i - 1), mask.geometry(i))
                || mask.sidebars.get(i).is_some_and(Option::is_some)
            {
                break;
            }
            let new = &frames[i];
            let Some((a, b)) = column.overlap(old, new) else {
                continue;
            };
            let top = (old.y + i64::from(old.frame.height)).max(new.y);
            let end = (old.y + self.end).min(new.y + i64::from(new.frame.height));
            if top >= end
                || repeats[i].as_ref().is_some_and(|r| {
                    r.column != b || r.rows.last().is_some_and(|row| row.end > top)
                })
            {
                continue;
            }
            // Compare whole visible text runs, not individual matching pixels.
            // An unrelated link in this strip must remain readable in full.
            let mut start = top;
            let mut same = true;
            for y in top..=end {
                check(cancel)?;
                if y < end {
                    let (f, local) = self.locate(frames, y - old.y);
                    let source = a.row(f, local);
                    let sample = b.row(&new.frame, (y - new.y) as u32);
                    if source
                        .chunks_exact(4)
                        .chain(sample.chunks_exact(4))
                        .any(|p| diff([p[0], p[1], p[2]], column.bg) > 8)
                    {
                        same &= a.ink_score(&source, &sample, 1, true) != 0;
                        continue;
                    }
                }
                if same && start < y {
                    match &mut repeats[i] {
                        Some(r) if r.rows.len() >= 256 => break,
                        Some(r) => r.rows.push(start..y),
                        slot => *slot = Some(Repeat::full(b, start..y)),
                    }
                }
                start = y + 1;
                same = true;
            }
        }
        Ok(())
    }
}
