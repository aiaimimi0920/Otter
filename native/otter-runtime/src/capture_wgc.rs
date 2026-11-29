//! Explicit one-shot monitor capture; independent device/two-frame pool, closed on completion rather than kept resident.
use crate::{
    capture_color::{self, ScRgb, SdrFrame},
    capture_readback::{self, Format},
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows::{
    core::Interface,
    Graphics::{
        Capture::*,
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{HMODULE, S_OK},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE, Direct3D11::*, Dxgi::IDXGIDevice, Gdi::HMONITOR,
        },
        System::WinRT::{Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop, *},
    },
};
#[path = "capture_wgc_factory.rs"]
pub mod factory;
#[path = "capture_wgc_lifetime.rs"]
pub mod lifetime;
#[path = "live_wgc.rs"]
pub mod live;
#[path = "record_window_capture.rs"]
pub mod recording;
const POOL_FRAMES: i32 = 2;
#[derive(Debug)]
pub enum Error {
    InvalidMonitor,
    Unsupported,
    Dimensions,
    Resized,
    Budget,
    Cancelled,
    Timeout,
    Api(windows::core::Error),
    Readback(capture_readback::Error),
}
/// Call only for explicitly authorized capture requests on background MTA threads; no picker or display-setting changes.
/// Preserve system capture borders without requesting border-removal permission; callbacks must neither wait for UI nor start another capture.
pub fn monitor<T>(
    monitor: HMONITOR,
    cancel: &AtomicBool,
    consume: impl FnOnce(&ScRgb<'_>) -> Result<T, capture_color::Error>,
) -> Result<T, Error> {
    capture(
        monitor,
        None,
        Format::Fp16,
        cancel,
        |context, texture| unsafe {
            capture_readback::with_frame(context, texture, cancel, consume)
        },
    )
}
/// region uses physical pixels within the target monitor; upper layers separately handle cross-monitor selections without implicit truncation.
pub fn monitor_region<T>(
    monitor: HMONITOR,
    region: capture_readback::Region,
    cancel: &AtomicBool,
    consume: impl FnOnce(&ScRgb<'_>) -> Result<T, capture_color::Error>,
) -> Result<T, Error> {
    capture(
        monitor,
        Some(region),
        Format::Fp16,
        cancel,
        |context, texture| unsafe {
            capture_readback::with_region(context, texture, region, cancel, consume)
        },
    )
}
pub fn monitor_region_sdr(
    monitor: HMONITOR,
    region: capture_readback::Region,
    cancel: &AtomicBool,
) -> Result<SdrFrame, Error> {
    capture(
        monitor,
        Some(region),
        Format::Bgra8,
        cancel,
        |context, texture| unsafe {
            capture_readback::sdr::region(context, texture, region, cancel)
        },
    )
}
fn capture<T>(
    monitor: HMONITOR,
    region: Option<capture_readback::Region>,
    format: Format,
    cancel: &AtomicBool,
    consume: impl FnOnce(&ID3D11DeviceContext, &ID3D11Texture2D) -> Result<T, capture_readback::Error>,
) -> Result<T, Error> {
    check(cancel)?;
    if monitor.0.is_null() {
        return Err(Error::InvalidMonitor);
    }
    let _apartment = lifetime::Apartment::new().map_err(Error::Api)?;
    if !factory::supported().map_err(Error::Api)? {
        return Err(Error::Unsupported);
    }
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
        .map_err(Error::Api)?;
    let item: GraphicsCaptureItem =
        unsafe { interop.CreateForMonitor(monitor).map_err(Error::Api)? };
    capture_item(
        &item,
        item.Size().map_err(Error::Api)?,
        region,
        format,
        cancel,
        consume,
    )
}
#[path = "capture_wgc_item.rs"]
mod item;
use item::{capture_item, device};
#[cfg(test)]
use item::{pool_bytes, validate_region};
fn same_size(expected: SizeInt32, actual: SizeInt32) -> bool {
    expected.Width == actual.Width && expected.Height == actual.Height
}
fn pending<T>(result: windows::core::Result<T>) -> windows::core::Result<Option<T>> {
    match result {
        Ok(frame) => Ok(Some(frame)),
        // windows-core 0.60 represents successful null interfaces as Error::empty / S_OK; do not swallow E_POINTER.
        Err(error) if error.code() == S_OK => Ok(None),
        Err(error) => Err(error),
    }
}
fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}
fn wait<T>(
    cancel: &AtomicBool,
    limit: Duration,
    mut next: impl FnMut() -> windows::core::Result<Option<T>>,
) -> Result<T, Error> {
    let start = Instant::now();
    loop {
        check(cancel)?;
        if let Some(frame) = next().map_err(Error::Api)? {
            return Ok(frame);
        }
        if start.elapsed() >= limit {
            return Err(Error::Timeout);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[cfg(test)]
#[path = "capture_wgc_tests.rs"]
mod tests;
