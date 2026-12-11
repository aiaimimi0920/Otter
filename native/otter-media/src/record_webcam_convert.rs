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
    // Precompute Q8 fixed-point bilinear taps once per frame (<= 320 entries)
    // so the 102,400-pixel inner loop runs purely on integer arithmetic.
    let build_tap = |idx: u32, origin: u32, limit: u32| {
        let f = origin as f32 + (idx as f32 * span / denom);
        let p0 = (f.floor() as u32).min(limit - 1);
        let p1 = (p0 + 1).min(limit - 1);
        let w1 = ((f - p0 as f32) * 256.0).round().clamp(0.0, 256.0) as u32;
        (p0, p1, 256 - w1, w1)
    };
    let mut x_taps = [(0u32, 0u32, 256u32, 0u32); MAX_WEBCAM_SIDE as usize];
    for (ox, slot) in x_taps[..out_side as usize].iter_mut().enumerate() {
        *slot = build_tap(ox as u32, crop_x, width);
    }
    for oy in 0..out_side {
        let (y0, y1, wy0, wy1) = build_tap(oy, crop_y, height);
        let row_dst = &mut bytes[(oy * out_side) as usize * 4..((oy + 1) * out_side) as usize * 4];
        for (&(x0, x1, wx0, wx1), dst) in x_taps[..out_side as usize]
            .iter()
            .zip(row_dst.chunks_exact_mut(4))
        {
            let p00 = sample_bgr(format, src, height, abs_stride, bottom_up, x0, y0);
            let p10 = if wx1 == 0 {
                p00
            } else {
                sample_bgr(format, src, height, abs_stride, bottom_up, x1, y0)
            };
            let (p01, p11) = if wy1 == 0 {
                (p00, p10)
            } else {
                let a = sample_bgr(format, src, height, abs_stride, bottom_up, x0, y1);
                let b = if wx1 == 0 {
                    a
                } else {
                    sample_bgr(format, src, height, abs_stride, bottom_up, x1, y1)
                };
                (a, b)
            };
            for c in 0..3 {
                let top = u32::from(p00[c]) * wx0 + u32::from(p10[c]) * wx1;
                let bot = u32::from(p01[c]) * wx0 + u32::from(p11[c]) * wx1;
                dst[c] = ((top * wy0 + bot * wy1 + 32_768) >> 16).min(255) as u8;
            }
            dst[3] = 255;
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
