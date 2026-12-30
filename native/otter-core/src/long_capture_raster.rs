//! One immutable layout for both bitmap and bounded-memory export. A four-row
//! halo reproduces lookahead at strip boundaries; never infer edges per strip.
use super::*;

pub struct Raster<'a> {
    pub(in crate::long_capture) snapshots: Option<&'a crate::long_capture::exposure::Snapshots>,
    pub(super) frames: &'a [SpatialFrame],
    pub(super) sticky: &'a StickyMask,
    pub(super) layout: Layout<'a>,
    pub(super) chrome: PanChrome,
    pub(super) cuts: Vec<Option<seam::Cut>>,
    pub(super) edges: (i64, i64, i64, i64),
    pub(super) left: i64,
    pub(super) top: i64,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) fill: bool,
}

impl<'a> Raster<'a> {
    pub(in crate::long_capture) fn new(
        frames: &'a [SpatialFrame],
        sticky: &'a StickyMask,
        mode: PanoramicCropMode,
        cancel: &AtomicBool,
    ) -> Result<Self, Error> {
        Self::trimmed(frames, sticky, mode, Default::default(), cancel)
    }
    pub(in crate::long_capture) fn trimmed(
        frames: &'a [SpatialFrame],
        sticky: &'a StickyMask,
        mode: PanoramicCropMode,
        trim: crate::long_capture::ManualTrim,
        cancel: &AtomicBool,
    ) -> Result<Self, Error> {
        let (x, y, w, h) = spatial::bounds(frames, cancel)?;
        let (cx, cy, width, height) = match mode {
            PanoramicCropMode::MaxCompleteRect => coverage::largest(frames, x, y, cancel)?,
            _ => (0, 0, w, h),
        };
        let (left, top, width, height) =
            trim.apply((x + i64::from(cx), y + i64::from(cy), width, height));
        if u64::from(width) * u64::from(height) > MAX_PANORAMIC_PIXELS {
            return Err(Error::OutputLimit);
        }
        super::super::output_bytes(width, height)?;
        // Without occluders every covered pixel is opaque. Prove this once
        // before spending a second raster pass on background samples.
        let fill = mode == PanoramicCropMode::FullEnvelopeBackgroundFill
            && (sticky.has_any() || coverage::largest(frames, x, y, cancel)? != (0, 0, w, h));
        let layout = Layout::new(frames, sticky, cancel)?;
        let cuts = if sticky.has_any() {
            Vec::new()
        } else {
            seam::cuts(frames, cancel)?
        };
        Ok(Self {
            snapshots: None,
            frames,
            sticky,
            layout,
            chrome: PanChrome::new(frames, sticky),
            cuts,
            edges: (x, y, x + i64::from(w), y + i64::from(h)),
            left,
            top,
            width,
            height,
            fill,
        })
    }
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn band(
        &self,
        start: u32,
        end: u32,
        cancel: &AtomicBool,
    ) -> Result<(SpatialComposite, usize), Error> {
        let lo = start.saturating_sub(4);
        let hi = (end + 4).min(self.height);
        let (image, _) = render(self, self.top + i64::from(lo), hi - lo, false, cancel)?;
        Ok((image, ((start - lo) * self.width * 4) as usize))
    }

    // Exactly the same samples as sample_outer_background, but only rasterize
    // the requested edge rows. Downsampled minimap colors are not equivalent.
    fn background(&self, cancel: &AtomicBool) -> Result<[u8; 3], Error> {
        let (w, h) = self.dimensions();
        let mut colors = [Vec::new(), Vec::new(), Vec::new()];
        let ys = std::iter::once(0)
            .chain((1..h.saturating_sub(1)).step_by((h / 64).max(1) as usize))
            .chain((h > 1).then_some(h - 1));
        for y in ys {
            let (image, offset) = self.band(y, y + 1, cancel)?;
            let step = if y == 0 || y + 1 == h {
                (w / 64).max(1)
            } else {
                (w - 1).max(1)
            };
            for x in (0..w).step_by(step as usize) {
                let i = offset + x as usize * 4;
                if image.pixels[i + 3] == 255 {
                    for (c, values) in colors.iter_mut().enumerate() {
                        values.push(image.pixels[i + c]);
                    }
                }
            }
        }
        if colors[0].is_empty() {
            return Ok([18, 12, 9]);
        }
        Ok(colors.map(|mut values| {
            values.sort_unstable();
            values[values.len() / 2]
        }))
    }

    /// Emit owned-for-the-call BGRA scanlines. Sink failure is terminal, and
    /// cancellation is checked even during very wide or slow encodes.
    pub fn rows<E>(
        &self,
        cancel: &AtomicBool,
        mut sink: impl FnMut(&mut [u8]) -> Result<(), E>,
    ) -> Result<Result<(), E>, Error> {
        let fill = if self.fill {
            Some(self.background(cancel)?)
        } else {
            None
        };
        let stride = self.width as usize * 4;
        let step = (4 * 1024 * 1024 / stride).clamp(1, 128);
        for start in (0..self.height).step_by(step) {
            let end = (start + step as u32).min(self.height);
            let (mut image, offset) = self.band(start, end, cancel)?;
            let data = image.pixels.as_mut_unique().ok_or(Error::Pixels)?;
            for row in
                data[offset..offset + (end - start) as usize * stride].chunks_exact_mut(stride)
            {
                check(cancel)?;
                if let Some(bg) = fill {
                    for p in row.chunks_exact_mut(4) {
                        if p[3] == 0 {
                            p[..3].copy_from_slice(&bg);
                            p[3] = 255;
                        }
                    }
                }
                if let Err(e) = sink(row) {
                    return Ok(Err(e));
                }
            }
        }
        check(cancel)?;
        Ok(Ok(()))
    }
    /// Exact count across the chosen output, including never visited corners.
    pub fn compose_with_missing(
        &self,
        cancel: &AtomicBool,
    ) -> Result<(SpatialComposite, u64), Error> {
        render(self, self.top, self.height, true, cancel)
    }
}
