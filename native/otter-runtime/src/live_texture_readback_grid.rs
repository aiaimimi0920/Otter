//! Sparse BGRA samples for a local Live alert. The staging buffer covers only
//! cell centres, never a full-size copy followed by CPU-side downsampling.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Grid {
    origin: [u32; 2],
    extent: [u32; 2],
}
impl Grid {
    fn new([w, h]: [u32; 2], centre: bool) -> Self {
        let (x, y) = if centre { (w / 4, h / 4) } else { (0, 0) };
        Self {
            origin: [x, y],
            extent: [w - 2 * x, h - 2 * y],
        }
    }
    pub(super) fn size(self) -> (u32, u32) {
        (self.extent[0].min(16), self.extent[1].min(12))
    }
    fn coordinate(self, axis: usize, cell: u32, count: u32) -> u32 {
        self.origin[axis]
            + (u64::from(2 * cell + 1) * u64::from(self.extent[axis]) / u64::from(2 * count)) as u32
    }
    pub(super) unsafe fn copy(
        self,
        ctx: &ID3D11DeviceContext,
        source: &ID3D11Texture2D,
        staging: &ID3D11Texture2D,
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        let (cols, rows) = self.size();
        for y in 0..rows {
            check(cancel)?;
            let top = self.coordinate(1, y, rows);
            for x in 0..cols {
                let left = self.coordinate(0, x, cols);
                let area = D3D11_BOX {
                    left,
                    top,
                    front: 0,
                    right: left + 1,
                    bottom: top + 1,
                    back: 1,
                };
                ctx.CopySubresourceRegion(staging, 0, x, y, 0, source, 0, Some(&area));
            }
        }
        Ok(())
    }
}

impl Scratch {
    /// Sample at most 192 points on a background worker; no full-frame fallback.
    pub fn sample_grid(
        &mut self,
        frame: Arc<Frame<Texture>>,
        centre: bool,
        cancel: &AtomicBool,
    ) -> Result<SdrFrame, Error> {
        let grid = Grid::new([frame.resource.width, frame.resource.height], centre);
        unsafe {
            transfer(
                &frame.resource,
                cancel,
                crate::pixels::reserve,
                Some(&mut self.0),
                Some(grid),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_stays_inside_observed_pixels_and_caps_staging() {
        for dims in [[1, 1], [3, 5], [48, 96], [3840, 2160], [8191, 8192]] {
            for centre in [true, false] {
                let grid = Grid::new(dims, centre);
                let (w, h) = grid.size();
                assert!(w * h <= 192);
                for (i, count) in [w, h].into_iter().enumerate() {
                    let margin = if centre { dims[i] / 4 } else { 0 };
                    for cell in 0..count {
                        assert!(
                            (margin..dims[i] - margin).contains(&grid.coordinate(i, cell, count))
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn grid_warp_copies_exact_bgra_points_and_rejects_cancellation() {
        let (_, _, frame, bytes) = unsafe { super::super::tests::fixture() };
        let mut scratch = Scratch::default();
        let image = scratch
            .sample_grid(frame.clone(), false, &AtomicBool::new(false))
            .unwrap();
        assert_eq!((image.width, image.height), (3, 2));
        assert_eq!(&*image.pixels, bytes);
        assert!(matches!(
            scratch.sample_grid(frame, false, &AtomicBool::new(true)),
            Err(Error::Cancelled)
        ));
    }
}
