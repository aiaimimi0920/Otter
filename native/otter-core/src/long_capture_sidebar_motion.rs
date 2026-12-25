//! Confirm independent list motion using distributed text rows, not white space.
use super::{diff, gutters, AtomicBool, Column, Error, Frame, Sidebar, SpatialFrame, StickyBands};

// Only the lower exposure is docked. On an upward scroll this is the
// previous frame: the latest frame must remain an ordinary moving page.
pub(crate) fn crossing(
    frames: &[SpatialFrame],
    edges: StickyBands,
    cancel: &AtomicBool,
) -> Result<Option<Sidebar>, Error> {
    let last = frames.len() - 1;
    let (a, b) = (&frames[last - 1], &frames[last]);
    if a.x != b.x || a.y.abs_diff(b.y) <= 2 {
        return Ok(None);
    }
    let (upper, lower, source) = if b.y > a.y {
        (a, b, last)
    } else {
        (b, a, last - 1)
    };
    let dy = lower.y - upper.y;
    for column in gutters(&upper.frame, &lower.frame, edges.top)
        .into_iter()
        .flatten()
    {
        if let Some(delta) = column.crossing(&upper.frame, &lower.frame, dy, edges, cancel)? {
            return Ok(Some(Sidebar {
                column,
                source,
                origin: upper.y + delta,
                anchored: true,
            }));
        }
    }
    Ok(None)
}

impl Column {
    // Fractional scaling may alternate the entire list between two pixel
    // phases. Two different page positions must return to the same phase;
    // a column slowly drifting by one pixel per step is not a dock.
    pub(super) fn oscillates(self, frames: &[SpatialFrame], steps: usize) -> bool {
        if steps < 2 {
            return false;
        }
        let [a, b, c] = frames.last_chunk::<3>().unwrap();
        if a.x != b.x
            || b.x != c.x
            || a.y.abs_diff(b.y) <= 2
            || b.y.abs_diff(c.y) <= 2
            || a.y.abs_diff(c.y) <= 2
            || !self.fixed(&a.frame, &c.frame, c.y - a.y)
        {
            return false;
        }
        let h = b.frame.height;
        let stride = (self.hi - self.lo).div_ceil(96) as usize;
        let mut phases = [0u16; 2];
        for y in (1..h - 1).step_by(h.div_ceil(192) as usize) {
            let row = &self.row(&b.frame, y);
            if !self.textured(row, stride) && !self.textured(&self.row(&c.frame, y), stride) {
                continue;
            }
            if self.matches_row(&c.frame, y, row, stride) {
                continue;
            }
            let mut matched = false;
            for (i, v) in [y - 1, y + 1].into_iter().enumerate() {
                if self.matches_row(&c.frame, v, row, stride) {
                    if self.textured(row, stride) {
                        phases[i] |= 1 << (y * 12 / h);
                    }
                    matched = true;
                }
            }
            if !matched {
                return false;
            }
        }
        phases.into_iter().any(|p| p.count_ones() >= 4)
    }

    // Require one offset for a whole sampled scanline. Choosing the closest
    // neighbour per pixel would also match moving vertical stems and borders.
    fn matches_row(self, a: &Frame, y: u32, row: &[u8], step: usize) -> bool {
        self.ink_score(&self.row(a, y), row, step, true) != 0
    }

    fn textured(self, row: &[u8], step: usize) -> bool {
        row.chunks_exact(4)
            .step_by(step)
            .filter(|p| diff([p[0], p[1], p[2]], self.bg) > 24)
            .take(3)
            .count()
            >= 3
    }

    // Fractional browser scrolling can change some, but not all, glyph
    // baselines after docking. Insist on a majority at exactly zero motion,
    // with at most a small remainder unexplained even by a one-row repaint.
    pub(super) fn repainted(self, a: &Frame, b: &Frame, dy: i64) -> bool {
        let h = a.height;
        let step = (self.hi - self.lo).div_ceil(96) as usize;
        let (mut same, mut near, mut changed, mut follows_page) = (0, 0, 0, 0);
        let mut bands = 0u16;
        for y in (1..h - 1).step_by(h.div_ceil(192) as usize) {
            let row = &self.row(b, y);
            let ink = self.textured(row, step);
            if !ink && !self.textured(&self.row(a, y), step) {
                continue;
            }
            if self.matches_row(a, y, row, step) {
                same += 1;
                bands |= 1 << (y * 12 / h);
            } else if self.matches_row(a, y - 1, row, step) || self.matches_row(a, y + 1, row, step)
            {
                near += 1;
            } else {
                changed += 1;
            }
            let prev = i64::from(y) + dy;
            if ink
                && (0..i64::from(h)).contains(&prev)
                && self.matches_row(a, prev as u32, row, step)
            {
                follows_page += 1;
            }
        }
        same >= 8
            && bands.count_ones() >= 4
            && same > near + changed
            && changed * 8 <= same + near
            && follows_page * 2 < same
    }

    // The user can finish immediately after crossing a dock. Without a
    // stationary witness, require a unique strict translation and check that
    // it explains the column across the overlap, not just one moving badge.
    fn crossing(
        self,
        a: &Frame,
        b: &Frame,
        dy: i64,
        edges: StickyBands,
        cancel: &AtomicBool,
    ) -> Result<Option<i64>, Error> {
        let h = a.height;
        let step = (self.hi - self.lo).div_ceil(96) as usize;
        // A compact search bar can replace the original page header on the
        // very first scroll, before there are two identical bar exposures.
        let top = edges.top.max(h / 8);
        let stride = h.div_ceil(192) as usize;
        // Most columns just follow the article. Reject those before searching
        // every possible partial offset on every wheel step.
        let follows = |y, row: &[u8]| self.matches_row(a, y + dy as u32, row, step);
        let conflicts = (top..h.saturating_sub(dy as u32))
            .step_by(stride)
            .filter(|&y| {
                let row = &self.row(b, y);
                self.textured(row, step) && !follows(y, row)
            });
        if conflicts.take(4).count() < 4 {
            return Ok(None);
        }
        let Some(delta) = self.partial_shift(a, b, dy, cancel)? else {
            return Ok(None);
        };
        if dy - delta <= 2 {
            return Ok(None);
        }
        let bottom = h.saturating_sub(edges.bottom + delta as u32);
        let (mut good, mut bad, mut conflict) = (0, 0, 0);
        let mut bands = 0u16;
        for y in (top..bottom).step_by(stride) {
            let row = &self.row(b, y);
            let old = y + delta as u32;
            if !self.textured(row, step) && !self.textured(&self.row(a, old), step) {
                continue;
            }
            if !self.matches_row(a, old, row, step) {
                bad += 1;
                continue;
            }
            good += 1;
            bands |= 1 << (y * 12 / h);
            let prev = i64::from(y) + dy;
            if prev < i64::from(h) && !follows(y, row) {
                conflict += 1;
            }
        }
        Ok(
            (good >= 8 && good >= bad * 5 && conflict >= 4 && bands.count_ones() >= 4)
                .then_some(delta),
        )
    }
}
