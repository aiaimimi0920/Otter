//! Bound live storage without crossing physical viewports or losing dock witnesses.
use super::{AtomicBool, Error, PanoramicCropMode, PanoramicSession};
use crate::long_capture::{
    output_bytes,
    panoramic_compose::{MAX_PANORAMIC_PIXELS, MINIMAP_MAX_SIDE},
    spatial::coverage,
    MAX_FRAMES, MAX_INPUT_PIXELS,
};

impl PanoramicSession {
    pub fn admit_next(&self) -> Result<(), Error> {
        self.check_limits()?;
        // The live source needs up to three simultaneous stabilization buffers.
        let (w, h) = self.frames[0].frame.dimensions();
        if crate::pixels::available() < w as usize * h as usize * 12 {
            return Err(Error::InputLimit);
        }
        Ok(())
    }

    pub(super) fn check_limits(&self) -> Result<(), Error> {
        if self.accepted >= MAX_FRAMES {
            return Err(Error::FrameLimit);
        }
        let (w, h) = self.frames[0].frame.dimensions();
        if self.input_total + u64::from(w) * u64::from(h) > MAX_INPUT_PIXELS {
            return Err(Error::InputLimit);
        }
        Ok(())
    }

    // Check the actual shared headroom while the proposed frame is still
    // reversible. A limit stops recording with the last good image finishable.
    pub(super) fn check_finish_space(
        &self,
        (left, top, w, h): (i64, i64, u32, u32),
        available: usize,
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        let fits = |w: u32, h: u32| {
            self.output.check(w, h)?;
            if u64::from(w) * u64::from(h) > MAX_PANORAMIC_PIXELS {
                return Err(Error::OutputLimit);
            }
            // Composer scanline states plus the next live thumbnail.
            let bytes = output_bytes(w, h)? + h as usize + 4 * MINIMAP_MAX_SIDE.pow(2) as usize;
            if bytes > available {
                return Err(Error::InputLimit);
            }
            Ok(())
        };
        let envelope = fits(w, h);
        if envelope.is_ok() || self.crop_mode != PanoramicCropMode::MaxCompleteRect {
            return envelope;
        }
        let (_, _, cw, ch) = coverage::largest(&self.frames, left, top, cancel)?;
        fits(cw, ch)
    }

    pub(super) fn compact_scroll(&mut self) {
        let n = self.frames.len();
        if n < self.view_start + 5 {
            return;
        }
        // The newest triple is needed intact for temporal analysis. Its
        // cadence is counted separately from the retained frame indices.
        let i = n - 4;
        let (dx, dy) = self.motions[i - 1];
        let (ex, ey) = self.motions[i];
        if (dx == 0) == (dy == 0) || (dx.signum(), dy.signum()) != (ex.signum(), ey.signum()) {
            return;
        }
        let (w, h) = self.frames[i].frame.dimensions();
        let joined = (dx + ex, dy + ey);
        let mask = &mut self.sticky_mask;
        let side = |j| mask.sidebars.get(j).copied().flatten();
        let rail = |j| mask.rails.get(j).copied().flatten();
        // Plain 1D scrolls can keep the normal 35% registration overlap
        // instead of 50% when both overlaps are already proven byte-exact.
        // Do not thin loop-closure anchors or infer coverage through masks.
        let span = |percent| {
            joined.0.unsigned_abs() * 100 <= u64::from(w) * percent
                && joined.1.unsigned_abs() * 100 <= u64::from(h) * percent
        };
        let clean_run = || {
            span(65)
                && self.mode == super::LongCaptureMode::Auto1D
                && i > self.exact_start
                && !mask.has_any()
        };
        if !(span(50) || clean_run())
            || side(i - 1) != side(i)
            || side(i) != side(i + 1)
            || rail(i - 1) != rail(i)
            || rail(i) != rail(i + 1)
            || mask.sidebars.iter().flatten().any(|s| s.source == i)
            || self.snapshots.retains(i)
        {
            return;
        }
        // The endpoints cover the whole intervening viewport. Preserve body
        // overlap even with both sticky edges and their shadow guards removed.
        let rows = mask.body_rows(h, false, false);
        let body_w = w.saturating_sub(mask.bands.left + mask.bands.right);
        if joined.1.unsigned_abs() + 4 >= rows.len() as u64
            || joined.0.unsigned_abs() + 4 >= u64::from(body_w)
        {
            return;
        }
        // A large fixed panel may leave a narrow strip of document visible
        // only in the middle frame. Test both endpoints in world coordinates.
        let island = |j: usize| mask.floating.get(j).and_then(Option::as_deref);
        let body = |x: u32, y: u32| {
            rows.contains(&y)
                && (mask.bands.left..w - mask.bands.right).contains(&x)
                && !side(i).is_some_and(|s| s.column.contains(x))
                && !rail(i).is_some_and(|r| r.background(x, y).is_some())
        };
        for (a, b) in [(i - 1, i + 1), (i + 1, i - 1)] {
            let Some(panel) = island(a) else { continue };
            let translate = |x: u32, y: u32, j: usize| {
                (
                    (i64::from(x) + self.frames[a].x - self.frames[j].x) as u32,
                    (i64::from(y) + self.frames[a].y - self.frames[j].y) as u32,
                )
            };
            if panel.obstructs(|x, y| {
                if !body(x, y) {
                    return false;
                }
                let (u, v) = translate(x, y, i);
                if !body(u, v) || island(i).is_some_and(|m| m.at(u, v).is_some()) {
                    return false;
                }
                let (p, q) = translate(x, y, b);
                if body(p, q) && !island(b).is_some_and(|m| m.at(p, q).is_some()) {
                    return false;
                }
                let rgb = |j: usize, x: u32, y: u32| &self.frames[j].frame.run(x, y)[..3];
                rgb(i, u, v) != rgb(a, x, y)
            }) {
                return;
            }
        }
        self.frames.remove(i);
        self.snapshots.removed(i);
        if self.exact_start >= i {
            // Removing a non-exact link cannot prove the joined step exact.
            self.exact_start = self.exact_start.saturating_sub(1).max(i);
        }
        self.motions.remove(i);
        self.motions[i - 1] = joined;
        self.input_total -= u64::from(w) * u64::from(h);
        if i < mask.floating.len() {
            mask.floating.remove(i);
        }
        if i < mask.rails.len() {
            mask.rails.remove(i);
        }
        if i < mask.sidebars.len() {
            mask.sidebars.remove(i);
        }
        for s in mask.sidebars.iter_mut().flatten() {
            if s.source > i {
                s.source -= 1;
            }
        }
    }
}
