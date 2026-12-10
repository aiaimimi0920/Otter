//! Streaming 24-bit RGB dirty-rectangle incremental APNG encoder over a
//! caller-owned seekable staging stream. Reuses `changed_bounds_opaque` and
//! merges stationary frames via in-place `fcTL` delay patching.
use crate::{
    anim_quantize::{changed_bounds_opaque, Rect},
    byte_budget::Lease,
    pixels::{self, Pixels},
    record_apng_chunks::{
        actl_payload, bgra_rect_to_rgb24, compress_rgb_idat, fctl_payload, ihdr_payload,
        patch_actl, patch_fctl_delay, write_bytes, write_chunk, PNG_SIGNATURE,
    },
    record_webp::{OpaqueFrame, MAX_DURATION_MS, MAX_RECORD_BYTES},
};
use std::{
    io::{self, Seek, SeekFrom, Write},
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_DELAY_MS: u32 = 65_535;
const HOLD_RECT: Rect = Rect {
    x: 0,
    y: 0,
    width: 1,
    height: 1,
};

pub struct Apng<'a, W> {
    out: W,
    size: [u16; 2],
    last: Option<Pixels>,
    rgb: Vec<u8>,
    png_scratch: Vec<u8>,
    idat_scratch: Vec<u8>,
    rgb_lease: Option<Lease>,
    actl_data_pos: u64,
    last_fctl_data_pos: u64,
    last_fctl_payload: [u8; 26],
    next_seq: u32,
    num_frames: u32,
    held_ms: u32,
    total_ms: u32,
    end: u64,
    quota: u64,
    stop: &'a AtomicBool,
}

impl<'a, W: Write + Seek> Apng<'a, W> {
    pub fn start(mut out: W, size: [u16; 2], quota: u64, stop: &'a AtomicBool) -> io::Result<Self> {
        let [w, h] = size.map(u32::from);
        if w == 0 || h == 0 || w * h > 3840 * 2160 || out.seek(SeekFrom::End(0))? != 0 {
            return Err(io::Error::other("invalid APNG target or canvas"));
        }
        let mut s = Self {
            out,
            size,
            last: None,
            rgb: Vec::new(),
            png_scratch: Vec::new(),
            idat_scratch: Vec::new(),
            rgb_lease: None,
            actl_data_pos: 0,
            last_fctl_data_pos: 0,
            last_fctl_payload: [0; 26],
            next_seq: 0,
            num_frames: 0,
            held_ms: 0,
            total_ms: 0,
            end: 0,
            quota: quota.min(MAX_RECORD_BYTES),
            stop,
        };
        write_bytes(&mut s.out, &mut s.end, s.quota, s.stop, &PNG_SIGNATURE)?;
        let ihdr = ihdr_payload(size[0], size[1]);
        write_chunk(&mut s.out, &mut s.end, s.quota, s.stop, b"IHDR", &[&ihdr])?;
        let actl = actl_payload(0, 0);
        s.actl_data_pos = write_chunk(&mut s.out, &mut s.end, s.quota, s.stop, b"acTL", &[&actl])?;
        Ok(s)
    }

    pub fn encoded_len(&self) -> u64 {
        self.end
    }

    fn check(&self) -> io::Result<()> {
        if self.stop.load(Ordering::Acquire) {
            Err(io::Error::other("recording cancelled"))
        } else {
            Ok(())
        }
    }

    fn patch(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.check()?;
        self.out.seek(SeekFrom::Start(at))?;
        self.out.write_all(bytes)?;
        self.out.seek(SeekFrom::Start(self.end))?;
        Ok(())
    }

    pub fn frame(self, current: Pixels, ms: u32) -> io::Result<Self> {
        self.check()?;
        self.frame_opaque(OpaqueFrame::checked(current)?, ms)
    }

    pub fn frame_opaque(mut self, current: OpaqueFrame, ms: u32) -> io::Result<Self> {
        let current = current.into_pixels();
        self.total_ms = self
            .total_ms
            .checked_add(ms)
            .filter(|&t| ms != 0 && t <= MAX_DURATION_MS)
            .ok_or_else(|| io::Error::other("invalid APNG duration"))?;
        let rect = changed_bounds_opaque(self.size, self.last.as_deref(), &current, || {
            self.stop.load(Ordering::Acquire)
        })
        .map_err(|e| io::Error::other(format!("APNG frame: {e:?}")))?;
        let Some(rect) = rect else {
            return self.extend_stationary(&current, ms);
        };
        let first_ms = ms.min(MAX_DELAY_MS);
        self.emit_rect(&current, rect, first_ms as u16)?;
        self.emit_holds(&current, ms - first_ms)?;
        self.last = Some(current);
        Ok(self)
    }

    fn extend_stationary(mut self, current: &[u8], ms: u32) -> io::Result<Self> {
        let add = ms.min(MAX_DELAY_MS - self.held_ms);
        if add != 0 {
            self.held_ms += add;
            let patched = patch_fctl_delay(&mut self.last_fctl_payload, self.held_ms as u16);
            self.patch(self.last_fctl_data_pos, &patched)?;
        }
        self.emit_holds(current, ms - add)?;
        Ok(self)
    }

    fn emit_holds(&mut self, current: &[u8], mut ms: u32) -> io::Result<()> {
        while ms > 0 {
            let chunk_ms = ms.min(MAX_DELAY_MS);
            self.emit_rect(current, HOLD_RECT, chunk_ms as u16)?;
            ms -= chunk_ms;
        }
        Ok(())
    }

    fn emit_rect(&mut self, current: &[u8], rect: Rect, delay_ms: u16) -> io::Result<()> {
        let need = usize::from(rect.width) * usize::from(rect.height) * 3;
        let grow = need > self.rgb.capacity();
        if let Some(lease) = self.rgb_lease.as_mut() {
            if !lease.grow_to(need) {
                return Err(io::Error::other("APNG pixel budget"));
            }
        } else {
            self.rgb_lease =
                Some(pixels::reserve(need).ok_or_else(|| io::Error::other("APNG pixel budget"))?);
        }
        if grow {
            self.rgb
                .try_reserve_exact(need.saturating_sub(self.rgb.len()))
                .map_err(|_| io::Error::other("APNG RGB allocation"))?;
        }
        self.rgb.resize(need, 0);
        bgra_rect_to_rgb24(
            current,
            self.size[0],
            rect,
            &mut self.rgb[..need],
            self.stop,
        )?;
        compress_rgb_idat(
            &self.rgb[..need],
            rect.width,
            rect.height,
            &mut self.png_scratch,
            &mut self.idat_scratch,
        )?;
        let fctl = fctl_payload(self.next_seq, rect, delay_ms);
        self.last_fctl_data_pos = write_chunk(
            &mut self.out,
            &mut self.end,
            self.quota,
            self.stop,
            b"fcTL",
            &[&fctl],
        )?;
        self.last_fctl_payload = fctl;
        if self.num_frames == 0 {
            write_chunk(
                &mut self.out,
                &mut self.end,
                self.quota,
                self.stop,
                b"IDAT",
                &[&self.idat_scratch],
            )?;
            self.next_seq += 1;
        } else {
            let seq = (self.next_seq + 1).to_be_bytes();
            write_chunk(
                &mut self.out,
                &mut self.end,
                self.quota,
                self.stop,
                b"fdAT",
                &[&seq, &self.idat_scratch],
            )?;
            self.next_seq += 2;
        }
        self.num_frames += 1;
        self.held_ms = u32::from(delay_ms);
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        if self.num_frames == 0 {
            return Err(io::Error::other("empty APNG recording"));
        }
        drop(self.last.take());
        drop(std::mem::take(&mut self.rgb));
        drop(std::mem::take(&mut self.png_scratch));
        drop(std::mem::take(&mut self.idat_scratch));
        drop(self.rgb_lease.take());
        write_chunk(
            &mut self.out,
            &mut self.end,
            self.quota,
            self.stop,
            b"IEND",
            &[],
        )?;
        let patched = patch_actl(self.num_frames, 0);
        self.patch(self.actl_data_pos, &patched)?;
        self.out.flush()?;
        self.check()?;
        Ok(self.out)
    }
}

#[cfg(test)]
#[path = "record_apng_encode_tests.rs"]
mod tests;
