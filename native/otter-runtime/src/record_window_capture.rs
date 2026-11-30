//! A recording holds one WGC window item until stop. A moving HWND must
//! never be reinterpreted as a monitor rectangle, even temporarily.
use super::*;
use crate::{live_window_target::Target, pixels};
use std::{io, marker::PhantomData, rc::Rc};
use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
#[path = "record_window_fit.rs"]
mod raster;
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
pub struct Window {
    target: Target,
    item: GraphicsCaptureItem,
    // Drop WinRT references before uninitializing their owning thread.
    _apt: lifetime::Apartment,
    _thread: PhantomData<Rc<()>>,
}
impl Window {
    pub fn open(target: Target) -> io::Result<Self> {
        bounds(&target)?;
        let apt = lifetime::Apartment::new().map_err(failed)?;
        if !factory::supported().map_err(failed)? {
            return Err(failed("WGC unavailable"));
        }
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(failed)?;
        let item = unsafe { interop.CreateForWindow(target.hwnd()) }.map_err(failed)?;
        bounds(&target)?;
        Ok(Self {
            target,
            item,
            _apt: apt,
            _thread: PhantomData,
        })
    }
    pub fn frame(&self, size: [u16; 2], cancel: &AtomicBool) -> io::Result<FittedFrame> {
        checked(&self.target, || {
            let extent = self.item.Size().map_err(failed)?;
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
            let frame = capture_item(
                &self.item,
                extent,
                Some(r),
                Format::Bgra8,
                cancel,
                |ctx, tex| unsafe { capture_readback::sdr::window(ctx, tex, r, cancel) },
            )
            .map_err(failed)?;
            if self.item.Size().map_err(failed)? != extent {
                return Err(failed("window resized during readback"));
            }
            fit(frame, size, cancel)
        })
    }
}
fn checked<T>(target: &Target, read: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    bounds(target)?;
    let result = read()?;
    bounds(target)?;
    Ok(result)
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
