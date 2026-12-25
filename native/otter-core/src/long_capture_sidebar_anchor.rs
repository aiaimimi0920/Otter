//! A list can gain rows and change line spacing when it docks. In that case
//! the adjacent frames need not agree on a translation of the entire column.
use super::lines::{self, Repeat};
use super::{
    check, diff, pixel, AtomicBool, Column, Error, Frame, Sidebar, SpatialFrame, StickyBands,
    StickyMask,
};

type Anchor = (Sidebar, StickyBands);

impl Column {
    // Map one world interval to both local crops; a lateral pan can clip
    // either side and must not claim any newly visible columns.
    pub(super) fn overlap(self, old: &SpatialFrame, new: &SpatialFrame) -> Option<(Self, Self)> {
        let left = (old.x + i64::from(self.lo)).max(new.x);
        let right = (old.x + i64::from(self.hi)).min(new.x + i64::from(new.frame.width));
        let local = |x| Self {
            lo: (left - x) as u32,
            hi: (right - x) as u32,
            ..self
        };
        (left < right).then(|| (local(old.x), local(new.x)))
    }
}

// A crop pan has a known translation, even if only one line of the dock is
// left. Compare the intersection against the last confirmed exposure, not
// against a newly estimated text offset. Never mask newly revealed pixels.
fn panned_copy(
    old: &SpatialFrame,
    witness: Option<&Frame>,
    new: &SpatialFrame,
    column: Column,
    bands: StickyBands,
    cancel: &AtomicBool,
) -> Result<Option<Repeat>, Error> {
    let Some((a, b)) = column.overlap(old, new) else {
        return Ok(None);
    };
    // A short first pan also exposes the lower part of the old sticky header.
    let top = old.y.max(new.y);
    let bottom = (old.y + i64::from(old.frame.height.saturating_sub(bands.bottom)))
        .min(new.y + i64::from(new.frame.height));
    if top >= bottom {
        return Ok(None);
    }
    let mut primary = true;
    let mut alternate = witness.filter(|_| old.x == new.x);
    for y in top..bottom {
        check(cancel)?;
        let sy = (y - old.y) as u32;
        let after = &b.row(&new.frame, (y - new.y) as u32);
        // A full overlap (including a possible cut through a glyph) needs
        // one intact matching exposure, not a row-wise mix of two phases.
        primary = primary && a.ink_score(&a.row(&old.frame, sy), after, 1, true) != 0;
        alternate = alternate.filter(|f| a.ink_score(&a.row(f, sy), after, 1, true) != 0);
        if !primary && alternate.is_none() {
            if old.x == new.x {
                return lines::matching(
                    (&old.frame, witness),
                    new,
                    column,
                    top..bottom,
                    new.y - old.y,
                    cancel,
                );
            }
            return Ok(None);
        }
    }
    Ok(Some(Repeat::full(b, top..bottom)))
}

fn clipped_rows(
    src: &SpatialFrame,
    witness: Option<&Frame>,
    frame: &SpatialFrame,
    column: Column,
    bounds: StickyBands,
    cancel: &AtomicBool,
) -> Result<Option<Repeat>, Error> {
    let h = frame.frame.height;
    let shift = if matches_sample(column, &frame.frame, &src.frame, 0, bounds) {
        0
    } else if let Some((d, _)) = prefix(&src.frame, &frame.frame, h / 3, column, bounds, cancel)? {
        d
    } else {
        0
    };
    let top = frame.y + i64::from(bounds.top);
    let end = frame.y + i64::from(h.saturating_sub(shift + bounds.bottom));
    lines::matching(
        (&src.frame, witness),
        frame,
        column,
        top..end,
        shift.into(),
        cancel,
    )
}

pub(super) fn repeats(
    frames: &[SpatialFrame],
    mask: &StickyMask,
    expanded: &[Option<Anchor>],
    cancel: &AtomicBool,
) -> Result<Vec<Option<Repeat>>, Error> {
    if mask.sidebars.is_empty() {
        return Ok(Vec::new());
    }
    let mut result = Vec::new();
    result.resize_with(frames.len(), || None);
    let at = |i| mask.sidebars.get(i).copied().flatten();
    let witness = |i: usize| {
        let side = at(i)?;
        [i.wrapping_sub(1), i + 1]
            .into_iter()
            .find(|&j| at(j) == Some(side))
            .map(|j| &frames[j].frame)
    };
    // Only a stationary pair can identify the original. Estimated matches
    // stop at a lateral turn; physical overlap is valid across crop pans only.
    for reverse in [false, true] {
        let mut prior: Option<Sidebar> = None;
        let mut exposure = None;
        for k in 0..frames.len() {
            let i = if reverse { frames.len() - 1 - k } else { k };
            let frame = &frames[i];
            if k > 0 {
                let prev = if reverse { i + 1 } else { i - 1 };
                if std::ptr::eq(mask.geometry(prev), mask.geometry(i)) {
                    exposure = None;
                }
            }
            if let Some((j, column)) = exposure {
                if result[i].is_none() && at(i).is_none() {
                    result[i] = panned_copy(
                        &frames[j],
                        witness(j),
                        frame,
                        column,
                        mask.geometry(j).bands,
                        cancel,
                    )?;
                }
            }
            if let Some(side) = prior {
                let src = &frames[side.source];
                if frame.x != src.x {
                    prior = None;
                } else if result[i].is_none()
                    && (frame.y >= side.origin + i64::from(src.frame.height)
                        || (frame.y > src.y
                            && at(i).is_none()
                            && std::ptr::eq(mask.geometry(i), mask.geometry(side.source))))
                    && at(i).is_none_or(|s| s.source != side.source)
                    && expanded
                        .get(i)
                        .copied()
                        .flatten()
                        .is_none_or(|(s, _)| s.source != side.source)
                {
                    result[i] = clipped_rows(
                        src,
                        witness(side.source),
                        frame,
                        side.column,
                        mask.geometry(i).bands,
                        cancel,
                    )?;
                    if let Some(repeat) = &mut result[i] {
                        repeat.source = Some(side.source);
                    }
                }
            }
            if let Some(s) = at(i) {
                if at(i.wrapping_sub(1)) == Some(s) || at(i + 1) == Some(s) {
                    // A re-established pair still witnesses the physical crop,
                    // even when an earlier pair owns the retained list.
                    if result[i].is_none() {
                        prior = Some(expanded.get(i).copied().flatten().map_or(s, |a| a.0));
                    }
                    exposure = Some((i, s.column));
                }
            }
        }
    }
    Ok(result)
}

// Sample actual ink positions, not the amount of ink: successive links often
// have the same height and width. One bitset per row keeps the search bounded.
fn signature(column: Column, frame: &Frame, y: u32) -> u64 {
    let width = column.hi - column.lo;
    let count = width.min(64);
    let mut bits = 0;
    for k in 0..count {
        let x = column.lo + (2 * k + 1) * width / (2 * count);
        if diff(pixel(frame, x, y), column.bg) > 48 {
            bits |= 1 << k;
        }
    }
    bits
}

fn agrees(a: u64, b: u64) -> bool {
    (a & b).count_ones() >= 4 && (a ^ b).count_ones() * 3 <= (a | b).count_ones()
}

fn prefix(
    upper: &Frame,
    sample: &Frame,
    limit: u32,
    column: Column,
    bounds: StickyBands,
    cancel: &AtomicBool,
) -> Result<Option<(u32, u32)>, Error> {
    let h = sample.height;
    if limit < 3 {
        return Ok(None);
    }
    let end = h.saturating_sub(bounds.bottom);
    let mut old = vec![0; h as usize];
    let mut rows = Vec::new();
    for y in bounds.top..end {
        check(cancel)?;
        old[y as usize] = signature(column, upper, y);
        if y % h.div_ceil(320) == 0 {
            let bits = signature(column, sample, y);
            if (4..=52).contains(&bits.count_ones()) {
                rows.push((y, bits));
            }
        }
    }
    if rows.len() < 12 {
        return Ok(None);
    }
    // Neighbouring baselines may round in opposite directions. Count each
    // row once per candidate, with a bonus for an exact vertical offset.
    let weight = |y: u32, bits: u64, d: u32| {
        let i = (y + d) as usize;
        if i + 1 >= end as usize || i == 0 {
            0
        } else if agrees(bits, old[i]) {
            3
        } else if agrees(bits, old[i - 1]) || agrees(bits, old[i + 1]) {
            2
        } else {
            0
        }
    };
    let mut scores = Vec::with_capacity(limit as usize + 1);
    for d in 0..=limit {
        check(cancel)?;
        scores.push(rows.iter().map(|&(y, b)| weight(y, b, d)).sum::<usize>());
    }
    let (d, &best) = scores
        .iter()
        .enumerate()
        .max_by_key(|(_, score)| *score)
        .unwrap();
    if d <= 2
        || best < 24
        || scores
            .iter()
            .enumerate()
            .any(|(i, &s)| i.abs_diff(d) > 2 && s * 4 >= best * 3)
    {
        return Ok(None);
    }
    let d = d as u32;
    let mut hits = 0;
    let mut first = h;
    let mut last = 0;
    let mut prefix_len = 0;
    for (i, &(y, b)) in rows.iter().enumerate() {
        if weight(y, b, d) != 0 {
            hits += 1;
            first = first.min(y);
            last = y;
            prefix_len = i + 1;
        }
    }
    if hits < 10
        || hits * 5 < rows.len() * 2
        || hits * 3 < prefix_len * 2
        || last.saturating_sub(first) < h / 5
    {
        return Ok(None);
    }
    // Start at the gap immediately above the first matched glyph. Never
    // relocate the lower half of a compact toolbar with the list.
    let mut start = first;
    let ink = |y| {
        column
            .row(sample, y)
            .chunks_exact(4)
            .any(|p| diff([p[0], p[1], p[2]], column.bg) > 24)
    };
    while start > bounds.top && ink(start - 1) {
        start -= 1;
    }
    if start > bounds.top && !ink(start - 1) {
        start -= 1;
    }
    Ok(Some((d, start)))
}

// An intervening repaint may split a run. Do not erase a different panel or
// page content below the list just because it shares the same flat gutter.
fn matches_sample(
    column: Column,
    frame: &Frame,
    sample: &Frame,
    offset: i64,
    bounds: StickyBands,
) -> bool {
    let h = frame.height;
    let end = h.saturating_sub(bounds.bottom);
    let (mut hits, mut total) = (0, 0);
    let mut bands = 0u16;
    for y in (bounds.top..end).step_by(h.div_ceil(128) as usize) {
        let other = i64::from(y) + offset;
        if other < i64::from(bounds.top) {
            continue;
        }
        if other >= i64::from(end) {
            break;
        }
        let bits = signature(column, frame, y);
        let reference = signature(column, sample, other as u32);
        if bits.count_ones().max(reference.count_ones()) < 4 {
            continue;
        }
        total += 1;
        if agrees(bits, reference) {
            hits += 1;
            bands |= 1 << (y * 12 / h);
        }
    }
    hits >= 6 && hits * 3 >= total * 2 && bands.count_ones() >= 3
}

// Reconcile only within a single physical view, never across a horizontal pan.
// A confirmed pair is mandatory; an isolated moving badge is not a source.
pub(super) fn recover(
    frames: &[SpatialFrame],
    mask: &StickyMask,
    cancel: &AtomicBool,
) -> Result<Vec<Option<Anchor>>, Error> {
    let mut result = Vec::new();
    if mask.sidebars.is_empty() {
        return Ok(result);
    }
    let mut begin = 0;
    while begin < frames.len() {
        let view = mask.geometry(begin);
        let mut end = begin + 1;
        while end < frames.len()
            && frames[end].x == frames[begin].x
            && std::ptr::eq(view, mask.geometry(end))
        {
            end += 1;
        }
        let at = |i| mask.sidebars.get(i).copied().flatten();
        let upper = (begin..end).min_by_key(|&i| frames[i].y).unwrap();
        let pair = (begin + 1..end)
            .filter_map(|i| {
                let s = at(i)?;
                (at(i - 1) == Some(s) && !s.anchored && (begin..end).contains(&s.source))
                    .then_some((s, i))
            })
            .max_by_key(|(s, _)| frames[s.source].y);
        if let Some((mut side, i)) = pair {
            let src = &frames[side.source];
            let witness = if i == side.source { i - 1 } else { i };
            let mut bounds = side.projection_bounds(&src.frame, &frames[witness].frame, view);
            // The first viewport may not yet contain enough of a late list.
            // Try the closest moving exposure too, without expanding the
            // displacement search or comparing every possible frame pair.
            let near = (begin..end)
                .filter(|&j| frames[j].y < src.y && at(j).is_none())
                .max_by_key(|&j| frames[j].y);
            let mut matched = None;
            for j in [Some(upper), near.filter(|&j| j != upper)]
                .into_iter()
                .flatten()
            {
                let limit = (src.y - frames[j].y).min(i64::from(src.frame.height / 3)) as u32;
                if let Some((shift, start)) = prefix(
                    &frames[j].frame,
                    &src.frame,
                    limit,
                    side.column,
                    bounds,
                    cancel,
                )? {
                    matched = Some((j, shift, start));
                    break;
                }
            }
            if let Some((reference, shift, start)) = matched {
                side.origin = frames[reference].y + i64::from(shift);
                bounds.top = start;
                result.resize(frames.len(), None);
                for j in begin..end {
                    check(cancel)?;
                    let frame = &frames[j];
                    if j == reference
                        || at(j).is_some_and(|other| other.source == side.source)
                        || matches_sample(side.column, &frame.frame, &src.frame, 0, bounds)
                        || (at(j).is_none()
                            && matches_sample(
                                side.column,
                                &frame.frame,
                                &frames[reference].frame,
                                frame.y - frames[reference].y,
                                bounds,
                            ))
                    {
                        result[j] = Some((side, bounds));
                    }
                }
            } else if at(upper).is_none()
                && upper < side.source
                && !matches_sample(side.column, &frames[upper].frame, &src.frame, 0, bounds)
                && matches_sample(
                    side.column,
                    &frames[upper].frame,
                    &frames[upper].frame,
                    0,
                    bounds,
                )
            {
                // A different text column owns its original pixels, including
                // white space: floating-tile backfill must not insert pieces
                // of the later dock in between those glyphs.
                result.resize(frames.len(), None);
                side.source = upper;
                side.origin = frames[upper].y;
                result[upper] = Some((side, view.bands));
            }
        }
        begin = end;
    }
    Ok(result)
}
