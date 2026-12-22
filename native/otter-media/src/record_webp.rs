//! Lossless delta animation. Only a completed private staging stream is returned;
//! seeking is used to extend holds without emitting identical frames.
use crate::{
    anim_quantize::{changed_bounds_opaque, opaque_bgra},
    byte_budget::Lease,
    pixels::{self, Pixels},
};
use image_webp::{ColorType, WebPEncoder};
use std::io::{self, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, Ordering};

/// Unified 3-minute region recording duration cap across silent, loopback audio, and direct MP4.
pub const MAX_DURATION_MS: u32 = 180_000;
/// Unified 5 GiB file-size cap for screen recordings.
pub const MAX_RECORD_BYTES: u64 = 5 << 30;
/// RIFF header stores `(file_len - 8)` in a 32-bit unsigned integer (~4 GiB container ceiling).
pub const MAX_RIFF_WEBP_BYTES: u64 = u32::MAX as u64;
/// Own the exact immutable buffer checked at admission; callers cannot label
/// arbitrary pixels opaque and have the RGB encoder discard their alpha.
pub struct OpaqueFrame(Pixels);
impl OpaqueFrame {
    pub(crate) fn into_pixels(self) -> Pixels {
        self.0
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn checked(pixels: Pixels) -> io::Result<Self> {
        if pixels.is_empty() || !opaque_bgra(&pixels) {
            return Err(io::Error::other(
                "expected flattened opaque recording surface",
            ));
        }
        Ok(Self(pixels))
    }
}
#[derive(Default)]
struct DeltaEncoder {
    rgb: Vec<u8>,
    still: Vec<u8>,
    rgb_lease: Option<Lease>,
}
pub struct Webp<'a, W> {
    out: W,
    size: [u16; 2],
    last: Option<Pixels>,
    delta: DeltaEncoder,
    duration_pos: u64,
    held_ms: u32,
    encoded_frames: u32,
    total_ms: u32,
    end: u64,
    quota: u64,
    stop: &'a AtomicBool,
}
fn u24(v: u32) -> [u8; 3] {
    let [a, b, c, _] = v.to_le_bytes();
    [a, b, c]
}
impl<'a, W: Write + Seek> Webp<'a, W> {
    pub fn start(mut out: W, size: [u16; 2], quota: u64, stop: &'a AtomicBool) -> io::Result<Self> {
        let [w, h] = size.map(u32::from);
        // VP8L has 14-bit dimensions. Cap the area as well as each axis.
        if w == 0
            || h == 0
            || w.max(h) > 16384
            || w * h > 3840 * 2160
            || out.seek(SeekFrom::End(0))? != 0
        {
            return Err(io::Error::other("invalid WebP target or canvas"));
        }
        let mut s = Self {
            out,
            size,
            last: None,
            delta: DeltaEncoder::default(),
            duration_pos: 0,
            held_ms: 0,
            encoded_frames: 0,
            total_ms: 0,
            end: 0,
            quota: quota.min(MAX_RIFF_WEBP_BYTES),
            stop,
        };
        s.append(b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0")?;
        s.append(&u24(w - 1))?;
        s.append(&u24(h - 1))?;
        s.append(b"ANIM\x06\0\0\0\0\0\0\xff\0\0")?;
        Ok(s)
    }
    fn check(&self) -> io::Result<()> {
        if self.stop.load(Ordering::Acquire) {
            Err(io::Error::other("recording cancelled"))
        } else {
            Ok(())
        }
    }
    /// Committed bytes in the working animation, not a forecast of another codec.
    pub fn encoded_len(&self) -> u64 {
        self.end
    }
    fn write_bytes(
        out: &mut W,
        end: &mut u64,
        quota: u64,
        stop: &AtomicBool,
        bytes: &[u8],
    ) -> io::Result<()> {
        if stop.load(Ordering::Acquire) {
            return Err(io::Error::other("recording cancelled"));
        }
        *end += bytes.len() as u64;
        if *end > quota {
            return Err(io::Error::other("WebP output quota exceeded"));
        }
        out.write_all(bytes)
    }
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        Self::write_bytes(&mut self.out, &mut self.end, self.quota, self.stop, bytes)
    }
    fn patch(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.check()?;
        self.out.seek(SeekFrom::Start(at))?;
        self.out.write_all(bytes)?;
        self.out.seek(SeekFrom::Start(self.end))?;
        Ok(())
    }
    /// Consecutive identical frames extend a hold, not the frame index.
    pub fn encoded_frames(&self) -> u32 {
        self.encoded_frames
    }
    pub fn frame(self, current: Pixels, ms: u32) -> io::Result<Self> {
        self.check()?;
        self.frame_opaque(OpaqueFrame::checked(current)?, ms)
    }
    pub fn frame_opaque(mut self, OpaqueFrame(current): OpaqueFrame, ms: u32) -> io::Result<Self> {
        self.total_ms = self
            .total_ms
            .checked_add(ms)
            .filter(|&t| ms != 0 && t <= MAX_DURATION_MS)
            .ok_or_else(|| io::Error::other("invalid WebP duration"))?;
        let header = self
            .delta
            .encode(self.size, self.last.as_deref(), &current, ms, self.stop)?;
        let Some(header) = header else {
            self.held_ms += ms;
            self.patch(self.duration_pos, &u24(self.held_ms))?;
            return Ok(self);
        };
        self.append(&header)?;
        self.duration_pos = self.end - 4;
        self.held_ms = ms;
        Self::write_bytes(
            &mut self.out,
            &mut self.end,
            self.quota,
            self.stop,
            &self.delta.still[12..],
        )?;
        self.last = Some(current);
        self.encoded_frames += 1;
        Ok(self)
    }
    pub fn finish(mut self) -> io::Result<W> {
        if self.last.is_none() {
            return Err(io::Error::other("empty WebP recording"));
        }
        // Release frame and scratch allocations before waiting for disk I/O.
        drop(self.last.take());
        drop(std::mem::take(&mut self.delta));
        let riff_len = u32::try_from(self.end - 8)
            .map_err(|_| io::Error::other("WebP RIFF container limit exceeded"))?;
        self.patch(4, &riff_len.to_le_bytes())?;
        self.out.flush()?;
        self.check()?;
        Ok(self.out)
    }
}

impl DeltaEncoder {
    // Keep pixel processing shared by buffered recording and file export.
    // None means extend the previous hold without emitting another chunk.
    #[inline(never)]
    fn encode(
        &mut self,
        size: [u16; 2],
        previous: Option<&[u8]>,
        current: &[u8],
        ms: u32,
        stop: &AtomicBool,
    ) -> io::Result<Option<[u8; 24]>> {
        let Some(rect) = changed_bounds_opaque(
            size,
            previous,
            current,
            otter_core::blur::cancel_check(stop),
        )
        .map_err(|e| io::Error::other(format!("WebP frame: {e:?}")))?
        else {
            return Ok(None);
        };
        // ANMF offsets are in pairs of pixels. Expand left/top using only
        // pixels from this same flattened frame, never the capture source.
        let x = rect.x & !1;
        let y = rect.y & !1;
        let w = rect.width + (rect.x - x);
        let h = rect.height + (rect.y - y);
        let need = usize::from(w) * usize::from(h) * 3;
        let grow = need > self.rgb.capacity();
        if let Some(lease) = self.rgb_lease.as_mut() {
            if !lease.grow_to(need) {
                return Err(io::Error::other("WebP pixel budget"));
            }
        } else {
            self.rgb_lease =
                Some(pixels::reserve(need).ok_or_else(|| io::Error::other("WebP pixel budget"))?);
        }
        if grow {
            self.rgb
                .try_reserve_exact(need.saturating_sub(self.rgb.len()))
                .map_err(|_| io::Error::other("WebP RGB allocation"))?;
        }
        self.rgb.resize(need, 0);
        let stride = usize::from(size[0]) * 4;
        let row_bytes = usize::from(w) * 4;
        let rgb_row = usize::from(w) * 3;
        for (row_idx, dst_row) in self.rgb[..need].chunks_exact_mut(rgb_row).enumerate() {
            if stop.load(Ordering::Acquire) {
                return Err(io::Error::other("recording cancelled"));
            }
            let start = (usize::from(y) + row_idx) * stride + usize::from(x) * 4;
            for (src, dst) in current[start..start + row_bytes]
                .chunks_exact(4)
                .zip(dst_row.chunks_exact_mut(3))
            {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
            }
        }
        self.still.clear();
        WebPEncoder::new(&mut self.still)
            .encode(&self.rgb[..need], w.into(), h.into(), ColorType::Rgb8)
            .map_err(io::Error::other)?;
        let chunk_len = self
            .still
            .get(12..)
            .filter(|c| c.starts_with(b"VP8L"))
            .ok_or_else(|| io::Error::other("expected lossless WebP chunk"))?
            .len();
        // One quota-checked write for the chunk prefix and fixed ANMF header.
        let mut header = [0; 24];
        header[..4].copy_from_slice(b"ANMF");
        header[4..8].copy_from_slice(&(16 + chunk_len as u32).to_le_bytes());
        for (field, v) in header[8..20]
            .chunks_exact_mut(3)
            .zip([x / 2, y / 2, w - 1, h - 1])
        {
            field.copy_from_slice(&u24(v.into()));
        }
        header[20..23].copy_from_slice(&u24(ms));
        header[23] = 2; // replace this rect; retain canvas after display
        Ok(Some(header))
    }
}
#[cfg(test)]
#[path = "record_webp_tests.rs"]
mod tests;
