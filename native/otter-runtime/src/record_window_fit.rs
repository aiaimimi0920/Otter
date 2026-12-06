//! Physical raster geometry only. A black bar is not a protection mask, and a
//! fitted frame carries neither permission nor evidence of uncloaked content.
use super::*;

#[derive(Clone, Debug)]
pub struct FitMap {
    source: [u32; 2],
    canvas: [u32; 2],
    offset: [u32; 2],
    extent: [u32; 2],
}
impl FitMap {
    pub fn source_size(&self) -> [u32; 2] {
        self.source
    }
    pub fn canvas_size(&self) -> [u32; 2] {
        self.canvas
    }
    /// Half-open content rectangle, expressed as (origin, extent). Exact
    /// per-axis forward scales are extent[i] / source_size()[i], not DPI.
    pub fn content(&self) -> ([u32; 2], [u32; 2]) {
        (self.offset, self.extent)
    }
    /// Which physical source pixel was sampled for this encoded pixel?
    /// Padding and points outside the canvas have no source coordinate.
    pub fn source_at(&self, x: u32, y: u32) -> Option<[u32; 2]> {
        let x = x.checked_sub(self.offset[0])?;
        let y = y.checked_sub(self.offset[1])?;
        let [dw, dh] = self.extent;
        (x < dw && y < dh).then(|| [x * self.source[0] / dw, y * self.source[1] / dh])
    }
}
#[derive(Clone)]
pub struct FittedFrame {
    map: FitMap,
    pixels: pixels::Pixels,
}
impl FittedFrame {
    pub fn mapping(&self) -> &FitMap {
        &self.map
    }
    pub fn into_pixels(self) -> pixels::Pixels {
        self.pixels
    }
}

pub(super) fn fit(frame: SdrFrame, size: [u16; 2], stop: &AtomicBool) -> io::Result<FittedFrame> {
    let [w, h] = size.map(u32::from);
    let (sw, sh) = (frame.width, frame.height);
    if w.min(h) == 0
        || sw.min(sh) == 0
        || w.max(h).max(sw).max(sh) > 16384
        || w * h > 3840 * 2160
        || sw * sh > 3840 * 2160
        || frame.pixels.len() != (sw * sh * 4) as usize
    {
        return Err(failed("invalid recording canvas"));
    }
    check(stop).map_err(failed)?;
    let (dw, dh) = if w * sh <= h * sw {
        (w, (w * sh / sw).max(1))
    } else {
        ((h * sw / sh).max(1), h)
    };
    let map = FitMap {
        source: [sw, sh],
        canvas: [w, h],
        offset: [(w - dw) / 2, (h - dh) / 2],
        extent: [dw, dh],
    };
    if (w, h) == (sw, sh) {
        return Ok(FittedFrame {
            map,
            pixels: frame.pixels,
        });
    }
    let len = (w * h * 4) as usize;
    let lease = pixels::reserve(len).ok_or_else(|| failed("recording fit budget"))?;
    let mut out = Vec::with_capacity(len);
    for y in 0..h {
        check(stop).map_err(failed)?;
        for x in 0..w {
            if let Some([sx, sy]) = map.source_at(x, y) {
                let off = ((sy * sw + sx) * 4) as usize;
                out.extend_from_slice(&frame.pixels[off..off + 4]);
            } else {
                out.extend_from_slice(&[0, 0, 0, 255]);
            }
        }
    }
    Ok(FittedFrame {
        map,
        pixels: pixels::Pixels::from_reserved(out, lease),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn color(x: u32, y: u32) -> [u8; 4] {
        [x as u8, y as u8, 77, 255]
    }
    fn raster(w: u32, h: u32) -> SdrFrame {
        SdrFrame {
            width: w,
            height: h,
            pixels: (0..h)
                .flat_map(|y| (0..w).flat_map(move |x| color(x, y)))
                .collect::<Vec<_>>()
                .into(),
        }
    }
    #[test]
    fn returned_map_matches_every_sample_and_asymmetric_bar() {
        // Independent, hand-tabulated samples; -1 denotes padding.
        let cases: &[([u32; 2], &[i32], &[i32], [u32; 2], [u32; 2])] = &[
            (
                [3, 2],
                &[0, 0, 0, 1, 1, 2, 2],
                &[-1, 0, 0, 1, 1, -1, -1],
                [0, 1],
                [7, 4],
            ),
            (
                [2, 3],
                &[-1, 0, 0, 1, 1, -1, -1],
                &[0, 0, 0, 1, 1, 2, 2],
                [1, 0],
                [4, 7],
            ),
            ([7, 3], &[0, 2, 4], &[-1, 0, -1], [0, 1], [3, 1]),
            ([3, 3], &[0, 1, 2], &[0, 1, 2], [0, 0], [3, 3]),
            ([1, 7], &[-1, 0, -1], &[0], [1, 0], [1, 1]),
            (
                [4, 4],
                &[-1, -1, 0, 1, 2, 3, -1, -1],
                &[0, 1, 2, 3],
                [2, 0],
                [4, 4],
            ),
        ];
        for &(src, xs, ys, offset, extent) in cases {
            let frame = raster(src[0], src[1]);
            let ptr = frame.pixels.as_ptr();
            let canvas = [xs.len() as u16, ys.len() as u16];
            let f = fit(frame, canvas, &AtomicBool::new(false)).unwrap();
            let m = f.mapping();
            assert_eq!(m.source_size(), src);
            assert_eq!(m.canvas_size(), canvas.map(u32::from));
            assert_eq!(m.content(), (offset, extent));
            if src == m.canvas_size() {
                assert_eq!(ptr, f.pixels.as_ptr());
            }
            for (y, &sy) in ys.iter().enumerate() {
                for (x, &sx) in xs.iter().enumerate() {
                    let expected = (sx >= 0 && sy >= 0).then_some([sx as u32, sy as u32]);
                    assert_eq!(m.source_at(x as u32, y as u32), expected);
                    let i = 4 * (y * xs.len() + x);
                    assert_eq!(
                        f.pixels[i..i + 4],
                        expected.map_or([0, 0, 0, 255], |[x, y]| color(x, y))
                    );
                }
            }
            for [x, y] in [
                [xs.len() as u32, 0],
                [0, ys.len() as u32],
                [u32::MAX, u32::MAX],
            ] {
                assert_eq!(m.source_at(x, y), None);
            }
        }
    }
    #[test]
    fn proportional_source_rasters_fit_the_same_physical_canvas() {
        const LEFT: [u8; 4] = [11, 22, 33, 255];
        const RIGHT: [u8; 4] = [55, 66, 77, 255];
        let expected = [LEFT, LEFT, LEFT, LEFT, RIGHT, RIGHT, RIGHT, RIGHT]
            .concat()
            .repeat(4);
        // Model the same logical content at different scales without invoking WGC or a monitor.
        for dpi in [96, 120, 144, 192] {
            let width = 8 * dpi / 96;
            let height = 4 * dpi / 96;
            let frame = SdrFrame {
                width,
                height,
                pixels: (0..width * height)
                    .flat_map(|i| if i % width < width / 2 { LEFT } else { RIGHT })
                    .collect::<Vec<_>>()
                    .into(),
            };
            let fitted = fit(frame, [8, 4], &AtomicBool::new(false)).unwrap();
            assert_eq!(fitted.mapping().content(), ([0, 0], [8, 4]), "{dpi} DPI");
            assert_eq!(&fitted.into_pixels()[..], expected, "{dpi} DPI");
        }
    }

    #[test]
    fn invalid_or_cancelled_rasters_never_return_pixels_or_geometry() {
        for (w, h, size) in [
            (0, 1, [1, 1]),
            (u32::MAX, 2, [1, 1]),
            (1, 1, [0, 1]),
            (1, 1, [4096, 4096]),
            (2, 2, [2, 2]),
        ] {
            let mut f = raster(1, 1);
            (f.width, f.height) = (w, h);
            assert!(fit(f, size, &AtomicBool::new(false)).is_err());
        }
        assert!(fit(raster(4, 4), [8, 4], &AtomicBool::new(true)).is_err());
    }
}
