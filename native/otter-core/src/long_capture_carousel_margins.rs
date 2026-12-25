//! Last-resort registration when a moving card fills the body overlap. The
//! container, not the moving content or the wheel speed, must prove the step.
use super::*;
use crate::long_capture::{carousel::Rect, panoramic, ApproximateMatch};

type Offset = (i64, i64);
struct Container {
    offset: Offset,
    strong: bool,
    area: Rect,
}

impl PanoramicSession {
    pub(super) fn alignment_mask(&self) -> Option<&StickyMask> {
        let mask = self.sticky_mask();
        mask.has_any().then_some(mask)
    }

    pub(super) fn stationary_card(
        &self,
        next: &Frame,
        axis: Option<Axis>,
        matched: PanoramicMatch,
        cancel: &AtomicBool,
    ) -> Result<bool, Error> {
        let Some(axis) = axis else { return Ok(false) };
        let n = self.frames.len();
        if n < self.view_start + 2 || matched == PanoramicMatch::Duplicate {
            return Ok(false);
        }
        let recent = &self.frames[n - 2..];
        if self.matches_tail(next, axis, true, cancel)? {
            return Ok(true);
        }
        if !matches!(matched, PanoramicMatch::Offset {dx,dy,..} if (dx,dy)!=self.velocity) {
            return Ok(false);
        }
        // A previously static card can start rotating during a pause, before
        // any measured exposure exists. Its moving margins still have history.
        Ok(margins(recent, next, axis, self.sticky_mask(), cancel)?
            .is_some_and(|card| card.offset == (0, 0)))
    }

    pub(super) fn retry_alignment(
        &mut self,
        next: &Frame,
        axis: Axis,
        reason: ApproximateMatch,
        cancel: &AtomicBool,
    ) -> Result<Option<(Offset, Option<Rect>)>, Error> {
        let n = self.frames.len();
        let prev = &self.frames[n - 1].frame;
        if n >= self.view_start + 2 {
            let recent = &self.frames[n - 2..];
            if let Some(card) = margins(recent, next, axis, self.sticky_mask(), cancel)? {
                // A faint rule needs corroboration from two preceding steps.
                // Never infer a displacement from the steps themselves.
                if card.offset == (0, 0)
                    || card.strong
                    || (n >= self.view_start + 3
                        && self.motions[n - 3..].iter().all(|&p| p == card.offset))
                {
                    return Ok(Some((card.offset, Some(card.area))));
                }
            }
            if n >= self.view_start + 3
                && self.motions[n - 3] == self.velocity
                && self.matches_tail(next, axis, false, cancel)?
            {
                return Ok(Some((self.velocity, None)));
            }
            if reason == ApproximateMatch::NoOverlap {
                return Ok(
                    panoramic::recover(recent, next, axis, self.alignment_mask(), cancel)?
                        .map(|p| (p, None)),
                );
            }
        }
        if reason == ApproximateMatch::Ambiguous && self.retry_strip.is_none() {
            self.retry_strip =
                panoramic::retry_strip(prev, next, axis, cancel)?.map(|rect| (axis, rect));
        }
        Ok(None)
    }
}

struct Track<'a> {
    a: &'a [u8],
    b: &'a [u8],
    stride: usize,
    start: usize,
    end: usize,
}

struct Edge {
    line: usize,
    before: [u8; 3],
    after: [u8; 3],
}

impl Track<'_> {
    fn rgb(&self, bytes: &[u8], line: usize) -> [u8; 3] {
        let i = line * self.stride;
        [bytes[i], bytes[i + 1], bytes[i + 2]]
    }

    // Sparse margin profiles, not a second text matcher. Cap transition
    // counts and pair comparisons, including on noisy video.
    fn edges(&self, bytes: &[u8]) -> Option<Vec<Edge>> {
        let mut edges = Vec::new();
        let mut before = self.rgb(bytes, self.start);
        for line in self.start + 1..self.end {
            let after = self.rgb(bytes, line);
            if before != after {
                if edges.len() == 32 {
                    return None;
                }
                edges.push(Edge {
                    line,
                    before,
                    after,
                });
                before = after;
            }
        }
        Some(edges)
    }

    fn shift(&self, clear: impl Fn(u32) -> bool) -> Option<(i64, bool)> {
        let a = self.edges(self.a)?;
        let b = self.edges(self.b)?;
        let mut delta = None;
        let mut strong = 0;
        let mut first = self.end;
        let mut last = 0;
        for edge in &a {
            let same = |v: &&Edge| edge.before == v.before && edge.after == v.after;
            let mut hits = b.iter().filter(same);
            let Some(other) = hits.next() else { continue };
            if hits.next().is_some() || a.iter().filter(same).count() != 1 {
                continue;
            }
            if ![edge.line, other.line]
                .into_iter()
                .all(|i| clear(i as u32) && clear(i as u32 - 1))
            {
                continue;
            }
            let d = edge.line as i64 - other.line as i64;
            if d == 0 || delta.is_some_and(|p| p != d) {
                return None;
            }
            delta = Some(d);
            first = first.min(edge.line);
            last = last.max(edge.line);
            strong += usize::from((0..3).any(|i| edge.before[i].abs_diff(edge.after[i]) >= 6));
        }
        let d = delta?;
        if last < first + 2 || d.unsigned_abs() * 100 > (self.end - self.start) as u64 * 65 {
            return None;
        }
        self.aligned(d).then_some((d, strong >= 2))
    }

    fn aligned(&self, d: i64) -> bool {
        let start = self.start + d.max(0) as usize;
        let end = self.end - (-d).max(0) as usize;
        (start..end).all(|i| self.rgb(self.a, i) == self.rgb(self.b, (i as i64 - d) as usize))
    }
}

fn margins(
    recent: &[SpatialFrame],
    b: &Frame,
    axis: Axis,
    mask: &StickyMask,
    cancel: &AtomicBool,
) -> Result<Option<Container>, Error> {
    let vertical = axis == Axis::Vertical;
    let [prior, prev] = recent else {
        return Ok(None);
    };
    let a = &prev.frame;
    let last = if vertical && prior.x == prev.x {
        prev.y - prior.y
    } else if !vertical && prior.y == prev.y {
        prev.x - prior.x
    } else {
        return Ok(None);
    };
    let (w, h) = a.dimensions();
    let bands = mask.bands;
    let (span, start, end, stride, cross) = if vertical {
        (w, bands.top, h.saturating_sub(bands.bottom), w * 4, 4)
    } else {
        (h, bands.left, w.saturating_sub(bands.right), 4, w * 4)
    };
    if end.saturating_sub(start) < 64 || span < 48 {
        return Ok(None);
    }
    let samples = span.min(384).min(512_000 / (end - start));
    if samples < 4 {
        return Ok(None);
    }
    let mut anchors = Vec::new();
    let mut unmatched = Vec::new();
    for j in 0..samples {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let x = j * (span - 1) / (samples - 1);
        let off = (x * cross) as usize;
        let track = Track {
            a: &a.bytes()[off..],
            b: &b.bytes()[off..],
            stride: stride as usize,
            start: start as usize,
            end: end as usize,
        };
        let clear = |y| {
            let (u, v) = if vertical { (x, y) } else { (y, x) };
            !mask.is_excluded_for_alignment(u, v, w, h)
        };
        // Previously translated margins can witness a pause, unlike an
        // always stationary toolbar or list. A coarse FAB block can cover
        // one flank: require a verified three-frame trajectory there.
        let previous = Track {
            a: &prior.frame.bytes()[off..],
            b: track.a,
            ..track
        };
        if track.aligned(0) {
            if previous.shift(clear).is_some_and(|(p, _)| p == last) {
                anchors.push((x, 0, false, true));
            } else if previous.shift(|_| true).is_some_and(|(p, _)| p == last) {
                anchors.push((x, 0, false, false));
            }
            continue;
        }
        if let Some((d, strong)) = track.shift(clear) {
            anchors.push((x, d, strong, true));
        } else if track.shift(|_| true).is_some_and(|(d, _)| d == last)
            && previous.shift(clear).is_some_and(|(d, _)| d == last)
        {
            anchors.push((x, last, false, false));
        } else {
            unmatched.push((x, track));
        }
    }
    if anchors.len() < 4 {
        return Ok(None);
    }
    let d = anchors[0].1;
    // Repeating edges cannot vote, but may agree with the independent
    // displacement. Only actual residuals delimit the moving interior.
    let (mut lo, mut hi) = (span, 0);
    let start = i64::from(start) + d.max(0);
    let end = i64::from(end) + d.min(0);
    let (mut from, mut to) = (end, start);
    for (x, track) in unmatched {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        for i in start..end {
            let p = track.rgb(track.a, i as usize);
            let q = track.rgb(track.b, (i - d) as usize);
            if (0..3).any(|c| p[c].abs_diff(q[c]) >= 5) {
                lo = lo.min(x);
                hi = hi.max(x);
                from = from.min(i);
                to = to.max(i + 1);
            }
        }
    }
    if hi.saturating_sub(lo) < span / 10 || to - from < 12 {
        return Ok(None);
    }
    let mut strong = [0, 0];
    let mut count = [0, 0];
    let (mut left, mut right) = (0, span);
    let mut visible = 0;
    for (x, delta, textured, clear) in anchors {
        if (lo..=hi).contains(&x) {
            continue;
        }
        if d != delta {
            return Ok(None);
        }
        let side = usize::from(x > hi);
        count[side] += 1;
        strong[side] += usize::from(textured);
        visible += usize::from(clear);
        if x < lo {
            left = left.max(x + 1);
        } else {
            right = right.min(x);
        }
    }
    if count.iter().any(|&n| n < 2) || visible < 2 {
        return Ok(None);
    }
    // A change reaching the crop edge is censored. Include the first
    // newly exposed pixel so coverage wins over sharpness on that side.
    let from = (from - 3).max(start - i64::from(d < 0));
    let to = (to + 3).min(end + i64::from(d > 0));
    let area = if vertical {
        Rect {
            x: left.into(),
            y: from,
            end_x: right.into(),
            end_y: to,
        }
    } else {
        Rect {
            x: from,
            y: left.into(),
            end_x: to,
            end_y: right.into(),
        }
    };
    let offset = if vertical { (0, d) } else { (d, 0) };
    Ok(Some(Container {
        offset,
        strong: strong.iter().all(|&v| v >= 2),
        area,
    }))
}
