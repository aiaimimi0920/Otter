//! A recording holds one WGC window item until stop. A moving HWND must
//! never be reinterpreted as a monitor rectangle, even temporarily.
use super::*;
use crate::{live_window_target::Target, pixels};
use std::{io, marker::PhantomData, rc::Rc};
use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};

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
    pub fn frame(&self, size: [u16; 2], cancel: &AtomicBool) -> io::Result<pixels::Pixels> {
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
// The encoder extent never changes. Scale physical WGC pixels, not logical
// coordinates or DPI ratios. Opaque black bars contain no desktop pixels.
fn fit(frame: SdrFrame, size: [u16; 2], stop: &AtomicBool) -> io::Result<pixels::Pixels> {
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
    if (w, h) == (sw, sh) {
        return Ok(frame.pixels);
    }
    let (dw, dh) = if w * sh <= h * sw {
        (w, (w * sh / sw).max(1))
    } else {
        ((h * sw / sh).max(1), h)
    };
    let (left, top) = ((w - dw) / 2, (h - dh) / 2);
    let len = (w * h * 4) as usize;
    let lease = pixels::reserve(len).ok_or_else(|| failed("recording fit budget"))?;
    let mut out = Vec::with_capacity(len);
    for y in 0..h {
        check(stop).map_err(failed)?;
        for x in 0..w {
            if (top..top + dh).contains(&y) && (left..left + dw).contains(&x) {
                let off = ((((y - top) * sh / dh) * sw + (x - left) * sw / dw) * 4) as usize;
                out.extend_from_slice(&frame.pixels[off..off + 4]);
            } else {
                out.extend_from_slice(&[0, 0, 0, 255]);
            }
        }
    }
    Ok(pixels::Pixels::from_reserved(out, lease))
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
            for row in p.chunks_exact(32) {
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
        for row in out.chunks_exact(32) {
            assert_eq!(row[..8], [0, 0, 0, 255].repeat(2));
            assert_eq!(row[8..24], [9, 8, 7, 255].repeat(4));
            assert_eq!(row[24..], [0, 0, 0, 255].repeat(2));
        }
        stop.store(true, Ordering::Release);
        assert!(fit(square(), canvas, &stop).is_err());
    }
}
