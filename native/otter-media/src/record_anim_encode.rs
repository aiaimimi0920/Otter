//! GIF89a stream over a caller-owned staging sink. Consuming transitions make
//! failed partial writes terminal; only `finish` writes the trailer and flushes.
use crate::{
    anim_quantize::{index, Rect},
    pixels::Pixels,
};
use std::{
    collections::HashMap,
    io::{self, Write},
    sync::atomic::{AtomicBool, Ordering},
};
#[cfg(test)]
#[path = "record_anim_encode_tests.rs"]
mod tests;
pub struct Gif<'a, W> {
    out: W,
    size: [u16; 2],
    previous: Option<Pixels>,
    elapsed: u16,
    remaining: usize,
    stop: &'a AtomicBool,
}
impl<'a, W: Write> Gif<'a, W> {
    pub fn start(
        out: W,
        size: [u16; 2],
        byte_limit: usize,
        stop: &'a AtomicBool,
    ) -> io::Result<Self> {
        let [w, h] = size;
        if w == 0 || h == 0 || usize::from(w) * usize::from(h) > 3840 * 2160 {
            return Err(io::Error::other("invalid GIF canvas"));
        }
        let mut s = Self {
            out,
            size,
            previous: None,
            elapsed: 0,
            remaining: byte_limit.min(crate::record_webp::MAX_RECORD_BYTES as usize),
            stop,
        };
        s.put(b"GIF89a")?;
        s.put(&w.to_le_bytes())?;
        s.put(&h.to_le_bytes())?;
        // No global palette: each delta owns a local palette.
        s.put(&[0x70, 0, 0])?;
        s.put(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00")?;
        Ok(s)
    }
    fn put(&mut self, b: &[u8]) -> io::Result<()> {
        if self.stop.load(Ordering::Acquire) {
            return Err(io::Error::other("recording cancelled"));
        }
        self.remaining = self
            .remaining
            .checked_sub(b.len())
            .ok_or_else(|| io::Error::other("GIF output quota exceeded"))?;
        self.out.write_all(b)
    }
    pub fn frame(mut self, pixels: Pixels, centiseconds: u16) -> io::Result<Self> {
        self.elapsed = self
            .elapsed
            .checked_add(centiseconds)
            .filter(|&t| {
                u32::from(t) <= crate::record_webp::MAX_DURATION_MS / 10 && centiseconds > 0
            })
            .ok_or_else(|| io::Error::other("invalid GIF duration"))?;
        let delta = index(self.size, self.previous.as_deref(), &pixels, || {
            self.stop.load(Ordering::Acquire)
        })
        .map_err(|e| io::Error::other(format!("GIF frame: {e:?}")))?;
        let (rect, palette, indices) = match &delta {
            Some(d) => (d.rect, d.palette.as_slice(), &d.indices[..]),
            // A stationary frame still accounts for its time in the final animation.
            None => (
                Rect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
                &[[0; 3]][..],
                &[0u8][..],
            ),
        };
        self.put(&[0x21, 0xf9, 4, 5])?; // retain previous image, transparent index zero
        self.put(&centiseconds.to_le_bytes())?;
        self.put(&[0, 0, 0x2c])?;
        for v in [rect.x, rect.y, rect.width, rect.height] {
            self.put(&v.to_le_bytes())?;
        }
        let entries = palette.len().max(2).next_power_of_two();
        let bits = entries.ilog2() as u8;
        self.put(&[0x80 | (bits - 1)])?;
        let mut table = [0u8; 768];
        for (src, dst) in palette.iter().zip(table.chunks_exact_mut(3)) {
            dst.copy_from_slice(src);
        }
        self.put(&table[..entries * 3])?;
        self.put(&[bits.max(2)])?;
        let stop = self.stop;
        compress(indices, bits.max(2), stop, |block| self.put(block))?;
        self.previous = Some(pixels);
        Ok(self)
    }
    pub fn finish(mut self) -> io::Result<W> {
        // Finishing no longer needs the previous frame; release it before I/O.
        drop(
            self.previous
                .take()
                .ok_or_else(|| io::Error::other("empty GIF recording"))?,
        );
        self.put(&[0x3b])?;
        self.out.flush()?;
        if self.stop.load(Ordering::Acquire) {
            return Err(io::Error::other("recording cancelled"));
        }
        Ok(self.out)
    }
}
// GIF LZW codes are LSB first; sub-block boundaries do not reset bit packing.
// The decoder's dictionary lags the encoder by one entry until the final code.
fn compress(
    indices: &[u8],
    bits: u8,
    stop: &AtomicBool,
    mut put: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let clear = 1u16 << bits;
    let end = clear + 1;
    let mut next = end + 1;
    let mut width = bits + 1;
    let mut dict = HashMap::<(u16, u8), u16>::with_capacity(4096);
    let mut buffer = [0u8; 256];
    let mut pos = 1;
    let mut packed = 0u32;
    let mut pending = 0;
    let mut emit = |code: u16, n: u8| -> io::Result<()> {
        packed |= u32::from(code) << pending;
        pending += n;
        while pending >= 8 {
            buffer[pos] = packed as u8;
            packed >>= 8;
            pending -= 8;
            pos += 1;
            if pos == 256 {
                buffer[0] = 255;
                put(&buffer)?;
                pos = 1;
            }
        }
        Ok(())
    };
    emit(clear, width)?;
    let mut prefix = u16::from(indices[0]);
    for (i, &suffix) in indices[1..].iter().enumerate() {
        if i % 4096 == 0 && stop.load(Ordering::Acquire) {
            return Err(io::Error::other("recording cancelled"));
        }
        if let Some(&code) = dict.get(&(prefix, suffix)) {
            prefix = code;
            continue;
        }
        emit(prefix, width)?;
        if next == 1 << width && width < 12 {
            width += 1;
        }
        if next < 4096 {
            dict.insert((prefix, suffix), next);
            next += 1;
        } else {
            emit(clear, width)?;
            dict.clear();
            next = end + 1;
            width = bits + 1;
        }
        prefix = u16::from(suffix);
    }
    emit(prefix, width)?;
    if next == 1 << width && width < 12 {
        width += 1;
    }
    emit(end, width)?;
    if pending != 0 {
        buffer[pos] = packed as u8;
        pos += 1;
    }
    if pos > 1 {
        buffer[0] = (pos - 1) as u8;
        put(&buffer[..pos])?;
    }
    put(&[0])
}
