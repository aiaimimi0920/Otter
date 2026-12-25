//! A recording holds one WGC window item until stop. A moving HWND must
//! never be reinterpreted as a monitor rectangle, even temporarily.
use super::*;
use crate::{live_window_target::Target, pixels};
use std::io;
use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
#[path = "record_follow_region.rs"]
pub mod follow_region;
#[path = "record_window_fit.rs"]
mod raster;
#[path = "record_capture_stream.rs"]
mod stream;
#[path = "record_tutorial_window.rs"]
pub mod tutorial;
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
    driver: RegionDriver,
    stream: stream::PersistentWgc,
}

enum RegionDriver {
    Fixed(stream::CachedDriver<pixels::Pixels>),
    Follow(follow_region::FollowRegion),
}

impl Region {
    pub fn open(target: crate::capture_target::Target) -> io::Result<Self> {
        Self::open_with_cursor(target, true)
    }
    pub fn open_with_cursor(
        target: crate::capture_target::Target,
        hide_cursor: bool,
    ) -> io::Result<Self> {
        target.validate().map_err(failed)?;
        let area = target.region();
        let monitor = target.monitor();
        let stream = stream::PersistentWgc::open_with_cursor(Some(area), hide_cursor, || {
            let interop =
                windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            unsafe { interop.CreateForMonitor(monitor) }
        })?;
        target.validate().map_err(failed)?;
        Ok(Self {
            target,
            stream,
            driver: RegionDriver::Fixed(Default::default()),
        })
    }
    pub fn cursor_hidden(&self) -> bool {
        self.stream.cursor_hidden()
    }
    pub fn frame(&mut self, cancel: &AtomicBool) -> io::Result<pixels::Pixels> {
        if !matches!(self.driver, RegionDriver::Fixed(_)) {
            self.driver = RegionDriver::Fixed(Default::default());
        }
        let RegionDriver::Fixed(driver) = &mut self.driver else {
            unreachable!()
        };
        let (target, stream) = (&self.target, &mut self.stream);
        driver.next(
            cancel,
            || target.validate().map_err(failed),
            |wait_initial| {
                let Some(frame) = stream.take_latest(wait_initial, cancel)? else {
                    stream.validate_delivery()?;
                    return Ok(None);
                };
                let (area, size) = (target.region(), stream.size());
                let sdr = stream.read_frame(&frame, |ctx, tex, content| {
                    if !same_size(size, content) {
                        return Err(failed("recording target changed"));
                    }
                    unsafe { capture_readback::sdr::region(ctx, tex, area, cancel) }.map_err(failed)
                })?;
                drop(frame);
                if (sdr.width, sdr.height) != (area.width, area.height) {
                    return Err(failed("recording target changed"));
                }
                stream.validate_delivery()?;
                Ok(Some(sdr.pixels))
            },
        )
    }
    pub fn frame_at(
        &mut self,
        dynamic_origin: Option<[i32; 2]>,
        cancel: &AtomicBool,
    ) -> io::Result<pixels::Pixels> {
        let Some(origin) = dynamic_origin else {
            return self.frame(cancel);
        };
        if !matches!(self.driver, RegionDriver::Follow(_)) {
            self.driver = RegionDriver::Follow(Default::default());
        }
        let RegionDriver::Follow(follow) = &mut self.driver else {
            unreachable!()
        };
        follow.frame_at(&self.target, &mut self.stream, origin, cancel)
    }
}
fn window_stream(hwnd: HWND, hide_cursor: bool) -> io::Result<stream::PersistentWgc> {
    stream::PersistentWgc::open_with_cursor(None, hide_cursor, || {
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        unsafe { interop.CreateForWindow(hwnd) }
    })
}

pub struct Window {
    target: Target,
    stream: stream::PersistentWgc,
    driver: stream::CachedDriver<FittedFrame>,
}
impl Window {
    pub fn open(target: Target) -> io::Result<Self> {
        Self::open_with_cursor(target, true)
    }
    pub fn open_with_cursor(target: Target, hide_cursor: bool) -> io::Result<Self> {
        bounds(&target)?;
        let stream = window_stream(target.hwnd(), hide_cursor)?;
        bounds(&target)?;
        Ok(Self {
            target,
            stream,
            driver: Default::default(),
        })
    }
    pub fn cursor_hidden(&self) -> bool {
        self.stream.cursor_hidden()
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
