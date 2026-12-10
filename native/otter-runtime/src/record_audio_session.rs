//! Opt-in WASAPI capture (`0`, `1`, or `2` endpoints). PCM exists only in
//! budgeted, zeroized process memory (no persistent sidecar or device IDs).
use crate::record_session::Session;
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};
use zeroize::Zeroizing;
#[cfg(any(test, feature = "test-support"))]
#[path = "record_audio_fixture.rs"]
pub mod fixture;
#[path = "record_audio_mix.rs"]
pub mod mix;
#[path = "record_loopback_stream.rs"]
mod streaming;
#[path = "record_wasapi.rs"]
mod wasapi;
pub use mix::{AudioSources, LiveMix, WAVEFORM_BUCKETS};
use streaming::Loopback;
#[path = "record_audio_track.rs"]
mod track;
use track::open_sources_with;
pub use track::{Capture, Track};
pub use wasapi::now;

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

pub fn open(source: Source) -> io::Result<Option<Capture>> {
    open_sources(AudioSources::from_source(source), LiveMix::default())
}

pub fn open_sources(sources: AudioSources, live: LiveMix) -> io::Result<Option<Capture>> {
    open_sources_with(sources, live, wasapi::open)
}

#[allow(dead_code)]
fn open_with(
    source: Source,
    factory: impl FnOnce(Source) -> io::Result<Box<dyn Device>>,
) -> io::Result<Option<Capture>> {
    let mut f = Some(factory);
    open_sources_with(AudioSources::from_source(source), LiveMix::default(), |s| {
        f.take().ok_or_else(|| io::Error::other("unexpected"))?(s)
    })
}

pub enum Input {
    Editable(Capture),
    Direct(Loopback),
}

impl Input {
    pub fn open(source: Source, direct: bool) -> io::Result<Option<Self>> {
        Self::open_sources(
            AudioSources::from_source(source),
            direct,
            LiveMix::default(),
        )
    }

    pub fn open_sources(
        sources: AudioSources,
        direct: bool,
        live: LiveMix,
    ) -> io::Result<Option<Self>> {
        Self::with_sources(sources, direct, live, wasapi::open)
    }

    #[cfg(test)]
    pub(super) fn with_device(
        source: Source,
        direct: bool,
        device: impl FnOnce(Source) -> io::Result<Box<dyn Device>>,
    ) -> io::Result<Option<Self>> {
        let mut f = Some(device);
        Self::with_sources(
            AudioSources::from_source(source),
            direct,
            LiveMix::default(),
            |s| f.take().ok_or_else(|| io::Error::other("unexpected"))?(s),
        )
    }

    pub(super) fn with_sources(
        sources: AudioSources,
        direct: bool,
        live: LiveMix,
        mut factory: impl FnMut(Source) -> io::Result<Box<dyn Device>>,
    ) -> io::Result<Option<Self>> {
        if !sources.any() {
            return Ok(None);
        }
        if !direct {
            return open_sources_with(sources, live, factory).map(|v| v.map(Self::Editable));
        }
        Loopback::open(sources, live, &mut factory).map(|v| Some(Self::Direct(v)))
    }

    pub fn first_frame(&mut self, elapsed: u64) {
        match self {
            Self::Editable(c) => c.first_frame(elapsed),
            Self::Direct(c) => c.first_frame(elapsed),
        }
    }

    pub fn update(
        &mut self,
        qpc: u64,
        s: &mut Session<'_>,
        active: bool,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        match self {
            Self::Editable(c) => c.update(qpc, s.elapsed_ms(), active, cancel),
            Self::Direct(c) => c.update(qpc, s.elapsed_ms(), active, cancel, |pcm| s.pcm(pcm)),
        }
    }

    pub fn finish(self, s: &mut Session<'_>) -> io::Result<Option<Track>> {
        let end = s.presentation_end();
        match self {
            Self::Editable(c) => c.finish(end).map(Some),
            Self::Direct(c) => {
                c.finish(end, |buf| s.pcm(buf))?;
                Ok(None)
            }
        }
    }
}
