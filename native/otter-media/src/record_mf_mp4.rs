//! Silent H.264/MP4 on a caller-owned, seekable staging stream. No filename,
//! device lookup or audio activation. The caller publishes only after finish.
use crate::{
    anim_quantize::even_extent,
    live_mf::{encode::pixels, Runtime},
};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    core::{Error, Result, PCWSTR},
    Win32::{
        Foundation::{E_ABORT, E_INVALIDARG, E_OUTOFMEMORY},
        Media::MediaFoundation::*,
    },
};
#[cfg(test)]
#[path = "record_aac_extent_tests.rs"]
mod aac_extent;
#[path = "record_mp4_audio.rs"]
mod audio;
#[path = "record_mp4_disk.rs"]
mod disk;
#[cfg(test)]
#[path = "record_mf_mp4_tests.rs"]
mod tests;
pub struct Mp4 {
    writer: IMFSinkWriter,
    track: u32,
    audio: Option<audio::Stream>,
    size: [u32; 2],
    padded: [u32; 2],
    pad: Vec<u8>,
    fps: i64,
    frames: i64,
    video_end_hns: i64,
    // Keep a conservative reservation for in-flight conversion surfaces. The
    // synchronous writer keeps its default throttling; never queue raw frames.
    _lease: crate::byte_budget::Lease,
    _runtime: Runtime,
}
fn invalid() -> Error {
    Error::from(E_INVALIDARG)
}
fn running(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Acquire) {
        Err(Error::from(E_ABORT))
    } else {
        Ok(())
    }
}
#[path = "record_mp4_setup.rs"]
mod setup;
impl Mp4 {
    /// One frame per accepted presentation tick. Paused/dropped wall time is
    /// not inferred here. Derive both endpoints to avoid rounded-duration drift.
    pub fn frame(self, bgra: &[u8], stop: &AtomicBool) -> Result<Self> {
        self.frame_until(bgra, stop, i64::MAX)
    }
    pub fn frame_until(self, bgra: &[u8], stop: &AtomicBool, end_hns: i64) -> Result<Self> {
        let time = self.frames * 10_000_000 / self.fps;
        let next = ((self.frames + 1) * 10_000_000 / self.fps).min(end_hns);
        self.write_span(bgra, stop, time, next)
    }
    /// One unchanged silent span is one H.264 sample with its actual duration,
    /// not a series of synthetic duplicate frames. Preserve millisecond source timestamps.
    pub fn silent_span(
        self,
        bgra: &[u8],
        stop: &AtomicBool,
        from_ms: u32,
        to_ms: u32,
    ) -> Result<Self> {
        if self.audio.is_some() {
            return Err(invalid());
        }
        self.record_span(bgra, stop, from_ms, to_ms)
    }
    pub fn record_span(
        self,
        bgra: &[u8],
        stop: &AtomicBool,
        from_ms: u32,
        to_ms: u32,
    ) -> Result<Self> {
        self.write_span(
            bgra,
            stop,
            i64::from(from_ms) * 10_000,
            i64::from(to_ms) * 10_000,
        )
    }
    fn write_span(mut self, bgra: &[u8], stop: &AtomicBool, time: i64, next: i64) -> Result<Self> {
        running(stop)?;
        if self.frames >= self.fps * 3600
            || next <= time
            || time != self.video_end_hns
            || next > 3600 * 10_000_000_i64
            || bgra.len() != (self.size[0] * self.size[1] * 4) as usize
        {
            return Err(invalid());
        }
        let input = if self.padded == self.size {
            bgra
        } else {
            let stride = self.padded[0] as usize * 4;
            let len = stride * self.padded[1] as usize;
            self.pad.clear();
            if self.pad.capacity() < len {
                self.pad
                    .try_reserve_exact(len - self.pad.capacity())
                    .map_err(|_| Error::from(E_OUTOFMEMORY))?;
            }
            for y in 0..self.padded[1] as usize {
                running(stop)?;
                if y < self.size[1] as usize {
                    let row = self.size[0] as usize * 4;
                    self.pad.extend_from_slice(&bgra[y * row..(y + 1) * row]);
                    if self.size[0] != self.padded[0] {
                        self.pad.extend([0, 0, 0, 255]);
                    }
                } else {
                    for _ in 0..self.padded[0] {
                        self.pad.extend([0, 0, 0, 255]);
                    }
                }
            }
            &self.pad
        };
        let sample = pixels::input(input, self.padded, time, stop)?;
        unsafe {
            sample.SetSampleDuration(next - time)?;
            running(stop)?;
            self.writer.WriteSample(self.track, &sample)?;
        }
        self.frames += 1;
        self.video_end_hns = next;
        Ok(self)
    }
    pub fn pcm(&mut self, data: &[u8], stop: &AtomicBool) -> Result<()> {
        self.audio
            .as_mut()
            .ok_or_else(invalid)?
            .write(&self.writer, data, stop)
    }
    pub fn finish(self, stop: &AtomicBool) -> Result<()> {
        running(stop)?;
        // Validate submitted media, not AAC packet duration (which may include padding).
        let expected_samples = ((self.video_end_hns * 48_000 + 5_000_000) / 10_000_000) as u64;
        if self.frames == 0
            || self
                .audio
                .as_ref()
                .is_some_and(|a| a.samples == 0 || a.samples != expected_samples)
        {
            return Err(invalid());
        }
        unsafe {
            self.writer.Finalize()?;
            // MPEG4 finalization closes its byte-stream view. Read back through
            // the staging owner's separate handle, never query the closed sink.
            running(stop)
        }
    }
}
