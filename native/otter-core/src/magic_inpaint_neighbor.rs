//! Keep a grazed terminal glyph out of a line repair. No OCR or mask expansion.
use super::{InpaintError, PixelRect};
use std::ops::Range;

#[derive(Default, Clone, Copy)]
struct Column {
    rows: u128,
    touched: u32,
    peak: u8,
}

// A narrow radical may be completely inside the mask even though the rest of
// its square glyph is outside. At a genuine seam, ink on adjacent columns is
// disconnected even diagonally. Only trust it at a plausible character pitch.
fn square_seam(cols: &[Column], first: usize, last: usize, reverse: bool) -> Option<usize> {
    let at = |i: usize| {
        if reverse {
            cols[cols.len() - 1 - i]
        } else {
            cols[i]
        }
    };
    let (a, b) = if reverse {
        (cols.len() - 1 - last, cols.len() - 1 - first)
    } else {
        (first, last)
    };
    let rows = cols[first..=last]
        .iter()
        .fold(0u128, |mask, c| mask | c.rows);
    let h = (128 - rows.leading_zeros() - rows.trailing_zeros()) as usize;
    if !(9..=56).contains(&h) || rows.count_ones() as usize + 2 < h {
        return None;
    }
    let n = (b + 1 - a) / h;
    if n == 0 || n > 8 {
        return None;
    }
    for overlap in (h / 6..=h * 4 / 9).rev() {
        let cut = b + 1 - overlap;
        let span = cut - a;
        if span < n * h || span > n * (h + 3) || cut + h > cols.len() {
            continue;
        }
        let before = at(cut - 1).rows;
        let after = at(cut).rows;
        if before == 0 || after == 0 || (before | before << 1 | before >> 1) & after != 0 {
            continue;
        }
        let inside = (cut - h..cut).fold(0, |r, i| r | at(i).rows);
        let outside = (b + 1..cut + h).fold(0, |r, i| r | at(i).rows);
        if (inside & outside & rows).count_ones() as usize * 4 >= h * 3 {
            return Some(if reverse { cols.len() - cut } else { cut });
        }
    }
    None
}

// Work in image coordinates. Keep the padded patch extent stable for replay,
// but restrict both the opaque rectangle shortcut and the regular mask.
pub(super) fn protect(
    src: &[u8],
    stride: usize,
    rect: PixelRect,
    mask: &mut [u8],
    cancelled: &impl Fn() -> bool,
) -> Result<Range<usize>, InpaintError> {
    let full = rect.x..rect.right();
    if !(10..=102).contains(&rect.height) || rect.width < 16 || rect.width > 1542 {
        return Ok(full);
    }
    let left = rect.x.saturating_sub(rect.height);
    let right = (rect.right() + rect.height).min(stride);
    let mut columns = vec![Column::default(); right - left];
    let distance = |a: &[u8; 4], b: &[u8; 4]| {
        a[0].abs_diff(b[0])
            .max(a[1].abs_diff(b[1]))
            .max(a[2].abs_diff(b[2]))
    };
    let scan = |y: usize| {
        let i = ((rect.y + y) * stride + left) * 4;
        src[i..i + (right - left) * 4].as_chunks::<4>().0
    };
    // Vote across the whole line: the crossbars of aligned digits can be
    // darker than half of an individual scanline. Verify support below.
    let mut paper = &scan(0)[0];
    let mut votes = 0;
    for y in (0..rect.height).step_by((rect.height / 16).max(1)) {
        for p in scan(y).iter().step_by((columns.len() / 48).max(1)) {
            if votes == 0 {
                paper = p;
            }
            if distance(p, paper) <= 12 {
                votes += 1;
            } else {
                votes -= 1;
            }
        }
    }
    let mut skipped = 0;
    for (y, row) in mask.chunks_exact(rect.width).enumerate() {
        if y % 16 == 0 && cancelled() {
            return Err(InpaintError::Cancelled);
        }
        if !row.contains(&1) {
            continue;
        }
        let pixels = scan(y);
        let near = pixels.iter().filter(|p| distance(p, paper) <= 12).count();
        if near * 4 < pixels.len() {
            skipped += 1;
            if skipped > rect.height / 4 {
                return Ok(full);
            }
            continue;
        }
        for (k, (col, p)) in columns.iter_mut().zip(pixels).enumerate() {
            if p[3] != 255 {
                return Ok(full);
            }
            let delta = distance(p, paper);
            col.peak = col.peak.max(delta);
            if delta < 22 {
                continue;
            }
            col.rows |= 1 << y;
            let x = k + left;
            if full.contains(&x) && row[x - rect.x] != 0 {
                col.touched += 1;
            }
        }
    }

    let mut keep = full.clone();
    // Adjacent small glyphs often meet at a pair of antialiased columns.
    // Split on strong strokes, then give each glyph its half of the fringe.
    let peak = columns.iter().map(|c| c.peak).max().unwrap();
    let threshold = (peak - peak / 3).max(22);
    let gap = |c: &&Column| c.peak < threshold;
    let Some(first_hit) = columns.iter().position(|c| c.touched != 0) else {
        return Ok(full);
    };
    let last_hit = columns.iter().rposition(|c| c.touched != 0).unwrap();
    let mut complete_rows = 0u128;
    let mut protected_rows = [0u128; 2];
    let mut start = 0;
    while start < columns.len() {
        if columns[start].peak < threshold {
            start += 1;
            continue;
        }
        let mut end = start;
        let mut rows = 0u128;
        let (mut ink, mut touched) = (0, 0);
        while end < columns.len() && columns[end].peak >= threshold {
            let c = columns[end];
            rows |= c.rows;
            ink += c.rows.count_ones();
            touched += c.touched;
            end += 1;
        }
        let width = end - start;
        let height = (128 - rows.leading_zeros() - rows.trailing_zeros()) as usize;
        if width >= 2
            && height >= 6
            && width * 2 <= height * 3
            && height * 4 >= rect.height - 6
            && rows.count_ones() >= 5
        {
            if touched * 5 >= ink * 4 {
                complete_rows |= rows;
            } else if touched == 0 {
                // A rounded cap can touch only the antialias fringe.
                if last_hit + 1 == start && columns[last_hit].peak < threshold {
                    keep.end = left + last_hit;
                    protected_rows[1] = rows;
                }
                if first_hit == end && columns[first_hit].peak < threshold {
                    keep.start = left + first_hit + 1;
                    protected_rows[0] = rows;
                }
            } else {
                // Count actual mask coverage, including the rounded end of a brush.
                // The first/last touched column of ink is not the brush centre.
                let run = &columns[start..end];
                let first = run.iter().position(|c| c.touched != 0).unwrap();
                let last = run.iter().rposition(|c| c.touched != 0).unwrap();
                if (last + 1 - first) * 2 < width && touched * 3 < ink * 2 {
                    // Leave up to two clean columns for the border sampler;
                    // matching strokes on both sides are not horizontal rules.
                    if first == 0 && last_hit < end {
                        let fringe = columns[..start]
                            .iter()
                            .rev()
                            .take(4)
                            .take_while(gap)
                            .count();
                        keep.end = left + start - fringe.div_ceil(2);
                        protected_rows[1] = rows;
                    }
                    if last + 1 == width && first_hit >= start {
                        let fringe = columns[end..].iter().take(4).take_while(gap).count();
                        keep.start = left + end + fringe.div_ceil(2);
                        protected_rows[0] = rows;
                    }
                }
            }
        }
        start = end;
    }
    if keep == full {
        if let Some(cut) = square_seam(&columns, first_hit, last_hit, false) {
            keep.end = left + cut;
        } else if let Some(cut) = square_seam(&columns, first_hit, last_hit, true) {
            keep.start = left + cut;
        }
    }
    // An isolated partial stroke is an intentional edit. Never turn a gesture
    // into a no-op, or guess across a gap in the middle of a curved stroke.
    if keep == full
        || keep.is_empty()
        || protected_rows
            .into_iter()
            .any(|rows| (rows & complete_rows).count_ones() * 2 < rows.count_ones())
    {
        return Ok(full);
    }
    let a = keep.start - rect.x;
    let b = keep.end - rect.x;
    if !mask
        .chunks_exact(rect.width)
        .any(|row| row[a..b].contains(&1))
    {
        return Ok(full);
    }
    for row in mask.chunks_exact_mut(rect.width) {
        row[..a].fill(0);
        row[b..].fill(0);
    }
    Ok(keep)
}
