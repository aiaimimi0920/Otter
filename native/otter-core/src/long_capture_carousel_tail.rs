//! Recover a clipped carousel's trailing link or controls. A padded guard can
//! cover this new text even though it was never observed to animate.
use super::*;
use std::collections::HashMap;

impl PanoramicSession {
    pub(super) fn matches_tail(
        &self,
        next: &Frame,
        axis: Axis,
        idle: bool,
        cancel: &AtomicBool,
    ) -> Result<bool, Error> {
        let n = self.frames.len();
        if n < self.view_start + 2 {
            return Ok(false);
        }
        let prev = &self.frames[n - 1].frame;
        let mask = self.sticky_mask();
        let bands = mask.bands;
        let (w, h) = prev.dimensions();
        let Some(area) = self.snapshots.measured(self.cursor, prev) else {
            return Ok(false);
        };
        let (last, lo, hi, from, to, span, step, stride) = match (axis, self.velocity) {
            (Axis::Vertical, (0, d)) => (
                d,
                bands.top,
                h.saturating_sub(bands.bottom),
                area.y,
                area.end_y,
                area.x.max(0)..area.end_x.min(i64::from(w)),
                4,
                w * 4,
            ),
            (Axis::Horizontal, (d, 0)) => (
                d,
                bands.left,
                w.saturating_sub(bands.right),
                area.x,
                area.end_x,
                area.y.max(0)..area.end_y.min(i64::from(h)),
                w * 4,
                4,
            ),
            _ => return Ok(false),
        };
        let (lo, hi) = (i64::from(lo), i64::from(hi));
        if last == 0
            || last.abs() * 100 > (hi - lo) * 65
            || hi - lo > 4096
            || span.end - span.start < 128
        {
            return Ok(false);
        }
        let d = if idle { 0 } else { last };
        // Never use the rotating rows themselves. Require the complete
        // sampled tail, not just the text, to agree at the proposed shift.
        // The last sliver of a card can extend beyond its previously
        // measured boundary. On a pause allow the first sixth to repaint,
        // still requiring previously scrolling text in the remaining body.
        let inset = if idle { (hi - lo) / 6 } else { d.abs() };
        let tail = if last > 0 {
            (to + 8).max(lo + inset)..hi
        } else {
            lo..(from - 8).min(hi - inset)
        };
        if tail.end - tail.start < 36 {
            return Ok(false);
        }
        let sample = |i: i64| span.start + i * (span.end - span.start - 1) / 127;
        let at = |f: &Frame, x: i64, y: i64| {
            let i = (y * i64::from(stride) + x * i64::from(step)) as usize;
            let bytes = f.bytes();
            [bytes[i], bytes[i + 1], bytes[i + 2]]
        };
        // Unchanged controls alone must not veto real movement elsewhere
        // on the page. Check that this particular card actually repainted.
        if idle {
            // The measured box can already be behind a toolbar while the
            // final lines of that same card are still in the allowed inset.
            let repaint = if last > 0 {
                from.max(lo)..tail.start
            } else {
                tail.end..to.min(hi)
            };
            let changed = repaint.step_by(2).any(|y| {
                (0..128).any(|i| {
                    let x = sample(i);
                    let p = at(prev, x, y);
                    let q = at(next, x, y);
                    (0..3).any(|c| p[c].abs_diff(q[c]) >= 5)
                })
            });
            if !changed {
                return Ok(false);
            }
        }
        let prior = &self.frames[n - 2].frame;
        let mut ink = Vec::new();
        let mut lanes = 0u16;
        for y in tail {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let mut hits = 0;
            let mut row = 0u16;
            let base = at(prev, span.start, y);
            for i in 0..128 {
                let x = sample(i);
                let p = at(prev, x, y);
                if p != at(next, x, y - d) {
                    return Ok(false);
                }
                let q = if idle {
                    at(prior, x, y)
                } else {
                    at(next, x, y)
                };
                if (0..3).all(|c| p[c].abs_diff(q[c]) < 12) {
                    continue;
                }
                let clear = |line: i64| {
                    let (u, v) = if axis == Axis::Vertical {
                        (x, line)
                    } else {
                        (line, x)
                    };
                    !mask.is_excluded_for_alignment(u as u32, v as u32, w, h)
                };
                if !clear(y) || !clear(y - d) {
                    continue;
                }
                if (0..3).all(|c| p[c].abs_diff(base[c]) < 12) {
                    continue;
                }
                // Fixed chrome cannot establish a pause. Only count pixels
                // that followed the last scroll or entered on its leading edge.
                if idle && (lo..hi).contains(&(y + last)) && at(prior, x, y + last) != p {
                    continue;
                }
                hits += 1;
                row |= 1 << (i / 8);
            }
            if hits >= 3 {
                ink.push(y);
                lanes |= row;
            }
        }
        if ink.len() < 10 || lanes.count_ones() < 3 || ink[ink.len() - 1] - ink[0] < 32 {
            return Ok(false);
        }
        // Hashes only veto repetitions. RGB equality above is mandatory.
        let unique = |f: &Frame| -> Result<_, Error> {
            let mut lines = HashMap::new();
            for y in lo..hi {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Error::Cancelled);
                }
                let mut hash = 1u64;
                for i in 0..128 {
                    let [b, g, r] = at(f, sample(i), y);
                    hash =
                        hash.wrapping_mul(16777619) ^ u64::from(u32::from_le_bytes([b, g, r, 0]));
                }
                lines.entry(hash).and_modify(|p| *p = -1).or_insert(y);
            }
            Ok(lines)
        };
        let a = unique(prev)?;
        let b = unique(next)?;
        let mut support = 0;
        for (key, y) in a {
            if ink.binary_search(&y).is_ok() && b.get(&key) == Some(&(y - d)) {
                support += 1;
            }
        }
        Ok(support >= 10)
    }
}
