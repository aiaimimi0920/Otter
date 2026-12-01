//! A recording holds one WGC window item until stop. A moving HWND must
//! never be reinterpreted as a monitor rectangle, even temporarily.
use super::*;
use crate::{live_window_target::Target, pixels};
use std::io;
use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
#[path = "record_window_fit.rs"]
mod raster;
#[path = "record_capture_stream.rs"]
mod stream;
use raster::fit;
pub use raster::{FitMap, FittedFrame};

fn failed(e: impl std::fmt::Debug) -> io::Error {
    io::Error::other(format!("recording window: {e:?}"))
}
pub fn bounds(target: &Target) -> io::Result<RECT> {
    target.validate().map_err(failed)?;
    let hwnd = target.hwnd();
    let mut affinity = 0;
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return Err(failed("window hidden or minimized"));
        }
        GetWindowDisplayAffinity(hwnd, &mut affinity).map_err(failed)?;
    }
    if affinity != WDA_NONE.0 {
        return Err(failed("window protected"));
    }
    target.frame_bounds().map_err(failed)
}
pub struct Region {
    target: crate::capture_target::Target,
    stream: stream::PersistentWgc,
    driver: stream::CachedDriver<pixels::Pixels>,
}
impl Region {
    pub fn open(target: crate::capture_target::Target) -> io::Result<Self> {
        target.validate().map_err(failed)?;
        let area = target.region();
        let monitor = target.monitor();
        let stream = stream::PersistentWgc::open(Some(area), || {
            let interop =
                windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            unsafe { interop.CreateForMonitor(monitor) }
        })?;
        target.validate().map_err(failed)?;
        Ok(Self {
            target,
            stream,
            driver: Default::default(),
        })
    }
    pub fn frame(&mut self, cancel: &AtomicBool) -> io::Result<pixels::Pixels> {
        let target = &self.target;
        let stream = &mut self.stream;
        self.driver.next(
            cancel,
            || target.validate().map_err(failed),
            |wait_initial| {
                let Some(frame) = stream.take_latest(wait_initial, cancel)? else {
                    stream.validate_delivery()?;
                    return Ok(None);
                };
                let area = target.region();
                let item_size = stream.size();
                let sdr = stream.read_frame(&frame, |ctx, tex, content| {
                    if !same_size(item_size, content) {
                        return Err(failed("recording target changed"));
                    }
                    unsafe { capture_readback::sdr::region(ctx, tex, area, cancel) }.map_err(failed)
                })?;
                if (sdr.width, sdr.height) != (area.width, area.height) {
                    return Err(failed("recording target changed"));
                }
                stream.validate_delivery()?;
                Ok(Some(sdr.pixels))
            },
        )
    }
}
pub struct Window {
    target: Target,
    stream: stream::PersistentWgc,
    driver: stream::CachedDriver<FittedFrame>,
}
impl Window {
    pub fn open(target: Target) -> io::Result<Self> {
        bounds(&target)?;
        let hwnd = target.hwnd();
        let stream = stream::PersistentWgc::open(None, || {
            let interop =
                windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            unsafe { interop.CreateForWindow(hwnd) }
        })?;
        bounds(&target)?;
        Ok(Self {
            target,
            stream,
            driver: Default::default(),
        })
    }
    pub fn frame(&mut self, size: [u16; 2], cancel: &AtomicBool) -> io::Result<FittedFrame> {
        let target = &self.target;
        let stream = &mut self.stream;
        self.driver.next(
            cancel,
            || bounds(target).map(|_| ()),
            |wait_initial| {
                let Some(mut frame) = stream.take_latest(wait_initial, cancel)? else {
                    stream.validate_delivery()?;
                    return Ok(None);
                };
                let mut extent = frame.0.ContentSize().map_err(failed)?;
                if !same_size(stream.size(), extent) {
                    drop(frame);
                    let (w, h) = (
                        u32::try_from(extent.Width).unwrap_or(0),
                        u32::try_from(extent.Height).unwrap_or(0),
                    );
                    if w.min(h) == 0 || w.max(h) > 16384 || w * h > 3840 * 2160 {
                        return Err(failed("window size exceeds recording limit"));
                    }
                    stream.recreate(extent, cancel)?;
                    frame = stream
                        .take_latest(true, cancel)?
                        .ok_or_else(|| failed("missing resized window frame"))?;
                    extent = frame.0.ContentSize().map_err(failed)?;
                    if !same_size(stream.size(), extent) {
                        return Err(failed("window resized during readback"));
                    }
                }
                let (w, h) = (extent.Width as u32, extent.Height as u32);
                if w.min(h) == 0 || w.max(h) > 16384 || w * h > 3840 * 2160 {
                    return Err(failed("window size exceeds recording limit"));
                }
                let r = capture_readback::Region {
                    left: 0,
                    top: 0,
                    width: w,
                    height: h,
                };
                let sdr = stream.read_frame(&frame, |ctx, tex, content| {
                    if !same_size(extent, content) {
                        return Err(failed("window resized during readback"));
                    }
                    unsafe { capture_readback::sdr::window(ctx, tex, r, cancel) }.map_err(failed)
                })?;
                drop(frame);
                let fitted = fit(sdr, size, cancel)?;
                stream.validate_delivery()?;
                Ok(Some(fitted))
            },
        )
    }
}
#[cfg(test)]
mod tests {
    //! No output device or WGC access: use physical pixel rasters of the same
    //! logical content as it would be rendered at different monitor scales.
    use super::*;
    #[test]
    fn window_dpi_rasters_fit_one_physical_canvas_without_desktop_padding() {
        let stop = AtomicBool::new(false);
        let canvas = [8, 4];
        for dpi in [96, 120, 144, 192] {
            let w = 8 * dpi / 96;
            let h = 4 * dpi / 96;
            let bytes = (0..w * h)
                .flat_map(|i| {
                    if i % w < w / 2 {
                        [11, 22, 33, 255]
                    } else {
                        [55, 66, 77, 255]
                    }
                })
                .collect::<Vec<_>>();
            let p = fit(
                SdrFrame {
                    width: w,
                    height: h,
                    pixels: bytes.into(),
                },
                canvas,
                &stop,
            )
            .unwrap();
            for row in p.into_pixels().chunks_exact(32) {
                assert_eq!(row[..16], [11, 22, 33, 255].repeat(4), "{dpi}");
                assert_eq!(row[16..], [55, 66, 77, 255].repeat(4), "{dpi}");
            }
        }
        let square = || SdrFrame {
            width: 4,
            height: 4,
            pixels: [9, 8, 7, 255].repeat(16).into(),
        };
        let out = fit(square(), canvas, &stop).unwrap();
        for row in out.into_pixels().chunks_exact(32) {
            assert_eq!(row[..8], [0, 0, 0, 255].repeat(2));
            assert_eq!(row[8..24], [9, 8, 7, 255].repeat(4));
            assert_eq!(row[24..], [0, 0, 0, 255].repeat(2));
        }
        stop.store(true, Ordering::Release);
        assert!(fit(square(), canvas, &stop).is_err());
    }
}
