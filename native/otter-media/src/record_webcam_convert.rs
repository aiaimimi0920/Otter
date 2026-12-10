//! Decode RGB32 / NV12 / YUY2 webcam samples into 1:1 center-cropped,
//! bilinearly downsampled (<= 320x320) opaque BGRA buffers under `Zeroizing` + pixel leases.
use std::{
    io,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use zeroize::Zeroizing;

pub const MAX_WEBCAM_SIDE: u32 = 320;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebcamPixelFormat {
    Rgb32,
    Nv12,
    Yuy2,
}

pub struct WebcamFrame {
    side: u32,
    bytes: Zeroizing<Vec<u8>>,
    _lease: crate::byte_budget::Lease,
}

impl WebcamFrame {
    pub fn side(&self) -> u32 {
        self.side
    }

    pub fn bgra(&self) -> &[u8] {
        &self.bytes
    }
}

#[derive(Default)]
pub struct LatestWebcamFrame {
    frame: Mutex<Option<Arc<WebcamFrame>>>,
    seq: AtomicU64,
    active: AtomicBool,
    disconnected: AtomicBool,
}

impl LatestWebcamFrame {
    pub fn publish(&self, frame: WebcamFrame) {
        self.publish_if_running(frame, &AtomicBool::new(false));
    }

    pub(crate) fn publish_if_running(&self, frame: WebcamFrame, stop: &AtomicBool) {
        if let Ok(mut slot) = self.frame.lock() {
            if stop.load(Ordering::Acquire) {
                return;
            }
            *slot = Some(Arc::new(frame));
            self.seq.fetch_add(1, Ordering::Release);
        }
    }

    pub fn latest(&self) -> (u64, Option<Arc<WebcamFrame>>) {
        self.frame
            .lock()
            .map_or((0, None), |frame| (self.seq(), frame.clone()))
    }

    pub fn seq(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::Release);
        if active {
            self.disconnected.store(false, Ordering::Release);
        }
    }

    pub fn mark_disconnected(&self) {
        self.disconnect_if_running(&AtomicBool::new(false));
    }

    pub(crate) fn disconnect_if_running(&self, stop: &AtomicBool) {
        if let Ok(mut slot) = self.frame.lock() {
            if !stop.load(Ordering::Acquire) {
                *slot = None;
                self.seq.fetch_add(1, Ordering::Release);
                self.active.store(false, Ordering::Release);
                self.disconnected.store(true, Ordering::Release);
            }
        }
    }

    pub fn take_disconnected(&self) -> bool {
        self.disconnected.swap(false, Ordering::AcqRel)
    }

    pub fn clear(&self) {
        if let Ok(mut slot) = self.frame.lock() {
            *slot = None;
            self.seq.fetch_add(1, Ordering::Release);
        }
    }
}

pub fn open_if_authorized<T>(
    authorized: bool,
    factory: impl FnOnce() -> io::Result<T>,
) -> io::Result<Option<T>> {
    if authorized {
        factory().map(Some)
    } else {
        Ok(None)
    }
}

#[inline]
fn yuv_to_bgr(y: i32, u: i32, v: i32) -> [u8; 3] {
    let c = y - 16;
    let d = u - 128;
    let e = v - 128;
    let r = (298 * c + 409 * e + 128) >> 8;
    let g = (298 * c - 100 * d - 208 * e + 128) >> 8;
    let b = (298 * c + 516 * d + 128) >> 8;
    [
        b.clamp(0, 255) as u8,
        g.clamp(0, 255) as u8,
        r.clamp(0, 255) as u8,
    ]
}

#[inline]
fn sample_bgr(
    format: WebcamPixelFormat,
    src: &[u8],
    height: u32,
    abs_stride: usize,
    bottom_up: bool,
    x: u32,
    y: u32,
) -> [u8; 3] {
    let row = if bottom_up {
        (height - 1 - y) as usize
    } else {
        y as usize
    };
    let row_off = row * abs_stride;
    match format {
        WebcamPixelFormat::Rgb32 => {
            let off = row_off + x as usize * 4;
            [src[off], src[off + 1], src[off + 2]]
        }
        WebcamPixelFormat::Nv12 => {
            let y_val = i32::from(src[row_off + x as usize]);
            let uv_base =
                height as usize * abs_stride + (row / 2) * abs_stride + ((x as usize) & !1);
            let u_val = i32::from(src[uv_base]);
            let v_val = i32::from(src[uv_base + 1]);
            yuv_to_bgr(y_val, u_val, v_val)
        }
        WebcamPixelFormat::Yuy2 => {
            let pair = row_off + ((x as usize) & !1) * 2;
            let y_val = i32::from(src[pair + if x & 1 == 0 { 0 } else { 2 }]);
            let u_val = i32::from(src[pair + 1]);
            let v_val = i32::from(src[pair + 3]);
            yuv_to_bgr(y_val, u_val, v_val)
        }
    }
}

pub fn convert_square(
    format: WebcamPixelFormat,
    src: &[u8],
    width: u32,
    height: u32,
    stride: i32,
) -> io::Result<WebcamFrame> {
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid webcam dimensions",
        ));
    }
    let min_stride = match format {
        WebcamPixelFormat::Rgb32 => width as usize * 4,
        WebcamPixelFormat::Yuy2 => (width as usize).div_ceil(2) * 4,
        WebcamPixelFormat::Nv12 => (width as usize).div_ceil(2) * 2,
    };
    let abs_stride = stride.unsigned_abs() as usize;
    if abs_stride < min_stride {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "webcam stride too small",
        ));
    }
    let needed = match format {
        WebcamPixelFormat::Nv12 => abs_stride * (height as usize + (height as usize).div_ceil(2)),
        _ => abs_stride * height as usize,
    };
    if src.len() < needed || (format == WebcamPixelFormat::Nv12 && (height < 2 || stride < 0)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "webcam buffer too short",
        ));
    }
    let bottom_up = stride < 0;
    let crop = width.min(height);
    let (crop_x, crop_y) = ((width - crop) / 2, (height - crop) / 2);
    let out_side = crop.min(MAX_WEBCAM_SIDE).max(1);
    let byte_len = out_side as usize * out_side as usize * 4;
    let lease = crate::pixels::reserve(byte_len).ok_or_else(|| {
        io::Error::new(io::ErrorKind::OutOfMemory, "webcam pixel budget exhausted")
    })?;
    let mut bytes = Zeroizing::new(vec![0u8; byte_len]);
    let denom = (out_side - 1).max(1) as f32;
    let span = crop.saturating_sub(1) as f32;
    for oy in 0..out_side {
        let fy = crop_y as f32 + (oy as f32 * span / denom);
        let y0 = (fy.floor() as u32).min(height - 1);
        let y1 = (y0 + 1).min(height - 1);
        let ty = fy - y0 as f32;
        for ox in 0..out_side {
            let fx = crop_x as f32 + (ox as f32 * span / denom);
            let x0 = (fx.floor() as u32).min(width - 1);
            let x1 = (x0 + 1).min(width - 1);
            let tx = fx - x0 as f32;
            let p00 = sample_bgr(format, src, height, abs_stride, bottom_up, x0, y0);
            let p10 = sample_bgr(format, src, height, abs_stride, bottom_up, x1, y0);
            let p01 = sample_bgr(format, src, height, abs_stride, bottom_up, x0, y1);
            let p11 = sample_bgr(format, src, height, abs_stride, bottom_up, x1, y1);
            let off = (oy * out_side + ox) as usize * 4;
            for c in 0..3 {
                let top = f32::from(p00[c]) * (1.0 - tx) + f32::from(p10[c]) * tx;
                let bot = f32::from(p01[c]) * (1.0 - tx) + f32::from(p11[c]) * tx;
                bytes[off + c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
            }
            bytes[off + 3] = 255;
        }
    }
    Ok(WebcamFrame {
        side: out_side,
        bytes,
        _lease: lease,
    })
}

#[cfg(test)]
#[path = "record_webcam_convert_tests.rs"]
mod tests;
