//! Worker-owned silent recording. Admission runs before the pixel producer;
//! late frames skip slots rather than causing a catch-up burst or an RGB queue.
use crate::{
    pixels::Pixels,
    record_webp::{OpaqueFrame, Webp},
};
use std::{
    io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
#[path = "record_audio_session.rs"]
pub mod audio;
#[path = "record_stage.rs"]
mod stage;
#[path = "record_session_stream.rs"]
mod stream;
#[path = "record_wait_timer.rs"]
pub mod wait_timer;
#[path = "record_webcam_track.rs"]
pub mod webcam_track;
pub use stage::{Recording, RecordingReader};

pub struct Session<'a> {
    stream: stream::Stream<'a>,
    pending: Option<(u64, OpaqueFrame)>,
    stop: &'a AtomicBool,
    fps: u32,
    limit_ms: u64,
    elapsed: u64,
    previous_tick: u64,
    last_slot: Option<u64>,
    paused: bool,
    admitted: u32,
    size: [u16; 2],
}
impl<'a> Session<'a> {
    pub fn supports_direct_size(size: [u32; 2]) -> bool {
        crate::record_mf_mp4::Mp4::supports_direct_size(size)
    }
    pub fn start(
        directory: &Path,
        size: [u16; 2],
        fps: u32,
        limit_ms: u64,
        disk_bytes: u64,
        now_ms: u64,
        stop: &'a AtomicBool,
    ) -> io::Result<Self> {
        Self::open(
            directory, size, fps, limit_ms, disk_bytes, now_ms, stop, false, false,
        )
    }
    pub fn direct_mp4(
        directory: &Path,
        size: [u16; 2],
        quota: u64,
        now: u64,
        stop: &'a AtomicBool,
    ) -> io::Result<Self> {
        let cap = u64::from(crate::record_webp::MAX_DURATION_MS);
        Self::open(directory, size, 60, cap, quota, now, stop, true, false)
    }
    pub fn loopback_mp4(
        directory: &Path,
        size: [u16; 2],
        quota: u64,
        now: u64,
        stop: &'a AtomicBool,
    ) -> io::Result<Self> {
        let cap = u64::from(crate::record_webp::MAX_DURATION_MS);
        Self::open(directory, size, 60, cap, quota, now, stop, true, true)
    }
    pub fn direct_mp4_with_fps(
        directory: &Path,
        size: [u16; 2],
        fps: u32,
        quota: u64,
        now: u64,
        stop: &'a AtomicBool,
        with_audio: bool,
    ) -> io::Result<Self> {
        let cap = u64::from(crate::record_webp::MAX_DURATION_MS);
        Self::open(
            directory, size, fps, cap, quota, now, stop, true, with_audio,
        )
    }
    fn pcm(&mut self, bytes: &[u8]) -> io::Result<()> {
        let stream::Stream::Direct { encoder, .. } = &mut self.stream else {
            return Err(io::Error::other("PCM requires direct MP4"));
        };
        encoder.pcm(bytes, self.stop).map_err(io::Error::other)
    }
    fn open(
        directory: &Path,
        size: [u16; 2],
        fps: u32,
        limit_ms: u64,
        disk_bytes: u64,
        now_ms: u64,
        stop: &'a AtomicBool,
        direct: bool,
        loopback: bool,
    ) -> io::Result<Self> {
        if !matches!(fps, 15 | 30 | 60)
            || !(1..=u64::from(crate::record_webp::MAX_DURATION_MS)).contains(&limit_ms)
            || stop.load(Ordering::Acquire)
        {
            return Err(io::Error::other("invalid or cancelled recording session"));
        }
        let disk = stage::Stage::create(directory, disk_bytes)?;
        // Coalesce ANMF header writes; never queue whole frames for disk I/O.
        let stream = if direct {
            let encoder = crate::record_mf_mp4::Mp4::recording_on_disk(
                &disk.file,
                disk_bytes,
                size.map(u32::from),
                fps,
                stop,
                loopback,
            )
            .map_err(io::Error::other)?;
            stream::Stream::Direct {
                encoder,
                stage: disk,
                end: 0,
            }
        } else {
            stream::Stream::Editable(Webp::start(
                io::BufWriter::with_capacity(64 << 10, disk),
                size,
                disk_bytes,
                stop,
            )?)
        };
        Ok(Self {
            stream,
            pending: None,
            stop,
            fps,
            limit_ms,
            elapsed: 0,
            previous_tick: now_ms,
            last_slot: None,
            paused: false,
            admitted: 0,
            size,
        })
    }
    fn advance(&mut self, now_ms: u64) -> io::Result<()> {
        if self.stop.load(Ordering::Acquire) {
            return Err(io::Error::other("recording cancelled"));
        }
        let delta = now_ms
            .checked_sub(self.previous_tick)
            .ok_or_else(|| io::Error::other("recording clock regressed"))?;
        self.previous_tick = now_ms;
        if !self.paused {
            self.elapsed = self.elapsed.saturating_add(delta).min(self.limit_ms);
        }
        Ok(())
    }
    pub fn elapsed_ms(&self) -> u64 {
        self.elapsed
    }
    pub fn staged_bytes(&self) -> u64 {
        match &self.stream {
            stream::Stream::Editable(w) => w.encoded_len(),
            stream::Stream::Direct { stage, .. } => stage.file.metadata().map_or(0, |m| m.len()),
        }
    }
    pub fn at_limit(&self) -> bool {
        self.elapsed == self.limit_ms
    }
    /// Owner supplies monotonic milliseconds, never wall-clock or key events.
    pub fn pause(mut self, now_ms: u64, paused: bool) -> io::Result<Self> {
        self.advance(now_ms)?;
        self.paused = paused;
        Ok(self)
    }
    /// Producer returns only the settled opaque display rectangle. Never
    /// invoke it for skipped/paused ticks. A failed transition discards the
    /// stage rather than offering a partial or reversible artifact.
    pub fn tick(
        self,
        now_ms: u64,
        produce: impl FnOnce() -> io::Result<Pixels>,
    ) -> io::Result<Self> {
        self.tick_if(now_ms, || produce().map(Some))
    }
    /// A control edge during readback invalidates this candidate, not the
    /// previously admitted frame or its elapsed time.
    pub fn tick_if(
        mut self,
        now_ms: u64,
        produce: impl FnOnce() -> io::Result<Option<Pixels>>,
    ) -> io::Result<Self> {
        self.advance(now_ms)?;
        let slot = self.elapsed * u64::from(self.fps) / 1000;
        if self.paused || self.at_limit() || self.last_slot == Some(slot) {
            return Ok(self);
        }
        let Some(pixels) = produce()? else {
            return Ok(self);
        };
        if pixels.len() != usize::from(self.size[0]) * usize::from(self.size[1]) * 4 {
            return Err(io::Error::other(
                "expected flattened opaque recording surface",
            ));
        }
        let pixels = OpaqueFrame::checked(pixels)?;
        self.check_cancel()?;
        if let Some((start, previous)) = self.pending.take() {
            self.stream = self
                .stream
                .frame(previous, (self.elapsed - start) as u32, self.stop)?;
        }
        self.pending = Some((self.elapsed, pixels));
        self.last_slot = Some(slot);
        self.admitted += 1;
        Ok(self)
    }
    fn check_cancel(&self) -> io::Result<()> {
        if self.stop.load(Ordering::Acquire) {
            Err(io::Error::other("recording cancelled"))
        } else {
            Ok(())
        }
    }
    pub fn admitted_frames(&self) -> u32 {
        self.admitted
    }
    /// Admission uses integer milliseconds. An early wake in the same slot
    /// waits only until the next boundary, not another full frame interval.
    pub fn next_wake_ms(&self) -> u64 {
        let fps = u64::from(self.fps);
        if self.paused {
            return 1000_u64.div_ceil(fps);
        }
        let next_slot = self.elapsed * fps / 1000 + 1;
        (next_slot * 1000).div_ceil(fps) - self.elapsed
    }
    /// A stop in the final frame's first millisecond still displays it for
    /// one millisecond. Audio uses the same exclusive presentation endpoint.
    pub fn presentation_end(&self) -> u64 {
        self.pending
            .as_ref()
            .map_or(self.elapsed, |(t, _)| self.elapsed.max(t + 1))
    }
    pub fn finish(mut self, now_ms: u64) -> io::Result<Recording> {
        self.advance(now_ms)?;
        let (start, pixels) = self
            .pending
            .take()
            .ok_or_else(|| io::Error::other("empty recording session"))?;
        // A stop in the first sample's millisecond is still one visible frame.
        let duration = (self.elapsed - start).max(1) as u32;
        let preview = self
            .stream
            .frame(pixels, duration, self.stop)?
            .finish(self.fps, self.stop)?;
        if self.stop.load(Ordering::Acquire) {
            return Err(io::Error::other("recording cancelled"));
        }
        Ok(preview)
    }
}
#[cfg(test)]
#[path = "record_direct_mp4_fps_tests.rs"]
mod direct_mp4_fps_tests;
#[cfg(test)]
#[path = "record_session_tests.rs"]
mod tests;
