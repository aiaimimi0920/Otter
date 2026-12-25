//! A confirmed dock can repaint only part of its list. Verify each remaining
//! line at one common offset, without treating gaps as proof of a match.
use super::{check, diff, AtomicBool, Column, Error, Frame, SpatialFrame};
use std::ops::Range;

pub(super) struct Repeat {
    pub column: Column,
    pub source: Option<usize>,
    pub(super) rows: Vec<Range<i64>>,
}

impl Repeat {
    pub fn full(column: Column, rows: Range<i64>) -> Self {
        Self {
            column,
            source: None,
            rows: std::iter::once(rows).collect(),
        }
    }

    pub fn at(&self, y: i64) -> Option<Column> {
        let i = self.rows.partition_point(|r| r.end <= y);
        self.rows.get(i)?.contains(&y).then_some(self.column)
    }

    pub fn covers(&self, range: Range<i64>) -> bool {
        matches!(self.rows.as_slice(), [only] if *only == range)
    }
}

pub(super) fn ink(column: Column, frame: &Frame, y: u32) -> Option<u32> {
    column
        .row(frame, y)
        .chunks_exact(4)
        .position(|p| diff([p[0], p[1], p[2]], column.bg) > 8)
        .map(|x| x as u32)
}

// The marker can be the only part painted in this exposure. Every visible
// stroke must still have a witness; additional ink (e.g. a new footer link)
// invalidates the whole line. Don't select a different shift per pixel.
pub(super) fn supported<'a>(
    column: Column,
    sample: &Frame,
    rows: Range<u32>,
    delta: i64,
    reference: impl Fn(i64) -> Option<std::borrow::Cow<'a, [u8]>>,
) -> bool {
    let (mut count, mut pale) = (0, 0);
    let height = rows.len();
    for y in rows {
        let other = i64::from(y) + delta;
        let Some(reference) = reference(other) else {
            // A one-pixel phase change at the physical edge leaves one
            // unpaired scanline. Only allow it on an otherwise intact glyph.
            if height >= 8 && (other == -1 || other == i64::from(sample.height)) {
                continue;
            }
            return false;
        };
        let old = reference.chunks_exact(4);
        for (a, b) in old.zip(column.row(sample, y).chunks_exact(4)) {
            let p = [b[0], b[1], b[2]];
            let contrast = diff(p, column.bg);
            if contrast <= 8 {
                continue;
            }
            if diff(p, [a[0], a[1], a[2]]) > 8 {
                return false;
            }
            count += usize::from(contrast >= 24);
            pale += 1;
        }
    }
    count >= 12 || pale >= 96
}

pub(super) fn matching(
    (src, witness): (&Frame, Option<&Frame>),
    sample: &SpatialFrame,
    column: Column,
    world: Range<i64>,
    shift: i64,
    cancel: &AtomicBool,
) -> Result<Option<Repeat>, Error> {
    matching_runs(sample, column, world, cancel, |rows| {
        // Never assemble a match out of parts of two different repaint phases.
        rows.len() >= 2
            && std::iter::once(src).chain(witness).any(|f| {
                [shift, shift - 1, shift + 1].into_iter().any(|delta| {
                    supported(column, &sample.frame, rows.clone(), delta, |y| {
                        (0..i64::from(f.height))
                            .contains(&y)
                            .then(|| column.row(f, y as u32))
                    })
                })
            })
    })
}

pub(super) fn matching_runs(
    sample: &SpatialFrame,
    column: Column,
    world: Range<i64>,
    cancel: &AtomicBool,
    matches: impl Fn(Range<u32>) -> bool,
) -> Result<Option<Repeat>, Error> {
    let mut rows = Vec::new();
    let mut y = (world.start - sample.y) as u32;
    let end = (world.end - sample.y) as u32;
    while y < end {
        check(cancel)?;
        if ink(column, &sample.frame, y).is_none() {
            y += 1;
            continue;
        }
        let start = y;
        y += 1;
        while y < end && ink(column, &sample.frame, y).is_some() {
            check(cancel)?;
            y += 1;
        }
        if matches(start..y) {
            // Limit fragmentation on pathological alternating scanlines.
            if rows.len() == 256 {
                return Ok(None);
            }
            rows.push(sample.y + i64::from(start)..sample.y + i64::from(y));
        }
    }
    let confirmed = rows.len() >= 2
        && rows.last().unwrap().end - rows[0].start >= i64::from(sample.frame.height / 16);
    Ok(confirmed.then_some(Repeat {
        column,
        rows,
        source: None,
    }))
}
