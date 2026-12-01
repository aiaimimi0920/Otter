//! Lossless delta animation. Only a completed private staging stream is returned;
//! seeking is used to extend holds without emitting identical frames.
use crate::{
    anim_quantize::changes,
    pixels::{self, Pixels},
};
use image_webp::{ColorType, WebPEncoder};
use std::io::{self, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, Ordering};

/// Silent capture keeps a bounded private delta stream; the disk quota still
/// wins for noisy scenes. Audio sessions retain their own shorter PCM limit.
pub const MAX_DURATION_MS: u32 = 300_000;
pub struct Webp<'a, W> {
    out: W,
    size: [u16; 2],
    last: Option<Pixels>,
    duration_pos: u64,
    held_ms: u32,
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
            duration_pos: 0,
            held_ms: 0,
            total_ms: 0,
            end: 0,
            quota: quota.min(256 << 20),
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
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.check()?;
        self.end += bytes.len() as u64;
        if self.end > self.quota {
            return Err(io::Error::other("WebP output quota exceeded"));
        }
        self.out.write_all(bytes)
    }
    fn patch(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.check()?;
        self.out.seek(SeekFrom::Start(at))?;
        self.out.write_all(bytes)?;
        self.out.seek(SeekFrom::Start(self.end))?;
        Ok(())
    }
    pub fn frame(mut self, current: Pixels, ms: u32) -> io::Result<Self> {
        self.total_ms = self
            .total_ms
            .checked_add(ms)
            .filter(|&t| ms != 0 && t <= MAX_DURATION_MS)
            .ok_or_else(|| io::Error::other("invalid WebP duration"))?;
        let rect = changes(
            self.size,
            self.last.as_deref(),
            &current,
            || self.stop.load(Ordering::Acquire),
            |_| {},
        )
        .map_err(|e| io::Error::other(format!("WebP frame: {e:?}")))?;
        let Some(rect) = rect else {
            self.held_ms += ms;
            self.patch(self.duration_pos, &u24(self.held_ms))?;
            return Ok(self);
        };
        // ANMF offsets are in pairs of pixels. Expand left/top using only
        // pixels from this same flattened frame, never the capture source.
        let x = rect.x & !1;
        let y = rect.y & !1;
        let w = rect.width + (rect.x - x);
        let h = rect.height + (rect.y - y);
        let n = usize::from(w) * usize::from(h);
        let _lease = pixels::reserve(n * 3).ok_or_else(|| io::Error::other("WebP pixel budget"))?;
        let mut rgb = Vec::with_capacity(n * 3);
        for row in y..y + h {
            self.check()?;
            let start = (usize::from(row) * usize::from(self.size[0]) + usize::from(x)) * 4;
            for p in current[start..start + usize::from(w) * 4].chunks_exact(4) {
                rgb.extend_from_slice(&[p[2], p[1], p[0]]);
            }
        }
        let mut still = Vec::new();
        WebPEncoder::new(&mut still)
            .encode(&rgb, w.into(), h.into(), ColorType::Rgb8)
            .map_err(io::Error::other)?;
        let chunk = still
            .get(12..)
            .filter(|c| c.starts_with(b"VP8L"))
            .ok_or_else(|| io::Error::other("expected lossless WebP chunk"))?;
        self.append(b"ANMF")?;
        self.append(&(16 + chunk.len() as u32).to_le_bytes())?;
        for v in [x / 2, y / 2, w - 1, h - 1] {
            self.append(&u24(v.into()))?;
        }
        self.duration_pos = self.end;
        self.held_ms = ms;
        self.append(&u24(ms))?;
        self.append(&[2])?; // replace this rect; retain canvas after display
        self.append(chunk)?;
        self.last = Some(current);
        Ok(self)
    }
    pub fn finish(mut self) -> io::Result<W> {
        if self.last.is_none() {
            return Err(io::Error::other("empty WebP recording"));
        }
        self.patch(4, &(self.end as u32 - 8).to_le_bytes())?;
        self.out.flush()?;
        self.check()?;
        Ok(self.out)
    }
}
#[cfg(test)]
#[path = "record_webp_tests.rs"]
mod tests;
