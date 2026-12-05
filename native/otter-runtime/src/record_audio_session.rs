//! An explicit MP4 grant opens exactly one endpoint. PCM exists only in
//! budgeted, zeroized process memory (no persistent sidecar or device IDs).
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};
use zeroize::Zeroizing;
#[cfg(any(test, feature = "test-support"))]
#[path = "record_audio_fixture.rs"]
pub mod fixture;
#[path = "record_wasapi.rs"]
mod wasapi;
pub use wasapi::now;
#[path = "record_loopback_stream.rs"]
mod streaming;
pub use streaming::Input;
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Source {
    #[default]
    Silent,
    Loopback,
    Microphone,
}
const BYTES_MS: usize = 96; // 48 kHz mono PCM16
pub const MAX_DURATION_MS: u64 = crate::record_webp::MAX_DURATION_MS as u64;
const MAX: usize = (MAX_DURATION_MS as usize) * BYTES_MS;
// A timestamp one QPC unit before consent is still before consent, even
// though its distance is smaller than one sample period. Both sinks must
// clip that sample rather than truncate the signed offset towards zero.
fn sample_offset(stamp: u64, origin: u64) -> i128 {
    ((i128::from(stamp) - i128::from(origin)) * 48_000).div_euclid(10_000_000)
}
pub struct Track {
    pcm: Zeroizing<Vec<u8>>,
    origin: usize,
    end: usize,
    _lease: crate::byte_budget::Lease,
}
impl Track {
    fn new() -> io::Result<Self> {
        let lease =
            crate::pixels::reserve(MAX).ok_or_else(|| io::Error::other("recording PCM budget"))?;
        Ok(Self {
            pcm: Zeroizing::new(vec![0; MAX]),
            origin: 0,
            end: 0,
            _lease: lease,
        })
    }
    pub fn slice(&self, start: u32, end: u32) -> io::Result<&[u8]> {
        if start >= end || u64::from(end) > MAX_DURATION_MS {
            return Err(io::Error::other("invalid audio trim"));
        }
        let last = self.origin + end as usize * BYTES_MS;
        if last > self.end {
            return Err(io::Error::other("audio timeline shorter than video"));
        }
        Ok(&self.pcm[self.origin + start as usize * BYTES_MS..last])
    }
}
pub(super) trait Device {
    fn start(&mut self) -> io::Result<()>;
    fn stop(&mut self) -> io::Result<()>;
    fn drain(
        &mut self,
        packet: &mut dyn FnMut(u64, &[u8]) -> io::Result<()>,
        cancel: &AtomicBool,
    ) -> io::Result<()>;
    fn reset(&mut self) -> io::Result<()>;
}
pub struct Capture {
    source: Source,
    device: Box<dyn Device>,
    track: Track,
    // QPC in 100ns, and the corresponding video active-time origin in ms.
    segment: Option<(u64, u64)>,
    first: Option<u64>,
}
pub fn open(source: Source) -> io::Result<Option<Capture>> {
    open_with(source, wasapi::open)
}
fn open_with(
    source: Source,
    factory: impl FnOnce(Source) -> io::Result<Box<dyn Device>>,
) -> io::Result<Option<Capture>> {
    if source == Source::Silent {
        return Ok(None);
    }
    let track = Track::new()?;
    let device = factory(source)?;
    Ok(Some(Capture {
        source,
        device,
        track,
        segment: None,
        first: None,
    }))
}
impl Capture {
    pub fn first_frame(&mut self, elapsed: u64) {
        self.first.get_or_insert(elapsed);
    }
    /// Both tracks use the worker's same pause/stop edge. Stop the client
    /// before draining the last packets; reset excludes preroll on resume.
    pub fn update(
        &mut self,
        qpc: u64,
        elapsed: u64,
        active: bool,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        if cancel.load(Ordering::Acquire) {
            return Err(io::Error::other("audio cancelled"));
        }
        if elapsed > MAX_DURATION_MS {
            return Err(io::Error::other("audio duration limit"));
        }
        if let Some((base, offset)) = self.segment {
            if !active {
                self.device.stop()?;
            }
            let pcm = &mut self.track.pcm;
            let high = &mut self.track.end;
            self.device.drain(
                &mut |stamp, data| {
                    if cancel.load(Ordering::Acquire) || data.len() % 2 != 0 {
                        return Err(io::Error::other("invalid or cancelled PCM packet"));
                    }
                    // Preserve silent gaps and ignore packet portions before this
                    // grant or after its pause edge, rather than sliding PCM left.
                    let sample = sample_offset(stamp, base);
                    let skip = (-sample).max(0).min((data.len() / 2) as i128) as usize * 2;
                    let start = (offset as usize * BYTES_MS).saturating_add(
                        usize::try_from(sample.max(0))
                            .unwrap_or(usize::MAX)
                            .saturating_mul(2),
                    );
                    let limit = if active {
                        MAX
                    } else {
                        elapsed as usize * BYTES_MS
                    };
                    let n = (data.len() - skip).min(limit.saturating_sub(start));
                    if n > 0 {
                        pcm[start..start + n].copy_from_slice(&data[skip..skip + n]);
                        *high = (*high).max(start + n);
                    }
                    Ok(())
                },
                cancel,
            )?;
            if !active {
                self.device.reset()?;
                self.segment = None;
                // At most a packet can straddle the sampled edge. Remove any
                // already buffered tail before reusing this timeline position.
                use zeroize::Zeroize;
                let edge = elapsed as usize * BYTES_MS;
                if self.track.end > edge {
                    self.track.pcm[edge..self.track.end].zeroize();
                    self.track.end = edge;
                }
            }
        } else if active {
            self.device.start()?;
            self.segment = Some((qpc, elapsed));
        }
        Ok(())
    }
    pub fn finish(mut self, elapsed: u64) -> io::Result<Track> {
        let first = self
            .first
            .ok_or_else(|| io::Error::other("empty audio timeline"))?;
        if self.segment.is_some()
            || elapsed > MAX_DURATION_MS
            || first > elapsed
            || first >= MAX_DURATION_MS
        {
            return Err(io::Error::other("unsealed audio timeline"));
        }
        if self.source == Source::Microphone && self.track.end <= first as usize * BYTES_MS {
            return Err(io::Error::other(
                "microphone returned no timestamped samples",
            ));
        }
        self.track.origin = first as usize * BYTES_MS;
        self.track.end = elapsed.max(first + 1) as usize * BYTES_MS;
        Ok(self.track)
    }
}
