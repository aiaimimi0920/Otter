//! Budgeted editable PCM tracks, segment admission and final timeline mixing.
use super::*;
use zeroize::Zeroize;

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

    pub fn waveform(&self) -> [u8; WAVEFORM_BUCKETS] {
        if self.end <= self.origin {
            return [0; WAVEFORM_BUCKETS];
        }
        mix::extract_waveform(&self.pcm[self.origin..self.end])
    }
}

pub struct Capture {
    sources: AudioSources,
    live: LiveMix,
    sys: Option<(Box<dyn Device>, Track)>,
    mic: Option<(Box<dyn Device>, Track)>,
    mic_unmuted: Option<(Vec<u64>, crate::byte_budget::Lease)>,
    last_elapsed: u64,
    segment: Option<(u64, u64)>,
    first: Option<u64>,
}

pub(super) fn open_sources_with(
    sources: AudioSources,
    live: LiveMix,
    mut factory: impl FnMut(Source) -> io::Result<Box<dyn Device>>,
) -> io::Result<Option<Capture>> {
    if !sources.any() {
        return Ok(None);
    }
    let sys = sources
        .loopback
        .then(|| -> io::Result<_> { Ok((factory(Source::Loopback)?, Track::new()?)) })
        .transpose()?;
    let mic = sources
        .microphone
        .then(|| -> io::Result<_> { Ok((factory(Source::Microphone)?, Track::new()?)) })
        .transpose()?;
    let mic_unmuted = if sources.microphone {
        let size = MAX_DURATION_MS as usize;
        let lease = crate::pixels::reserve(size * size_of::<u64>())
            .ok_or_else(|| io::Error::other("recording mix budget"))?;
        Some((vec![0; size], lease))
    } else {
        None
    };
    Ok(Some(Capture {
        sources,
        live,
        sys,
        mic,
        mic_unmuted,
        last_elapsed: 0,
        segment: None,
        first: None,
    }))
}

fn drain_track(
    (dev, track): &mut (Box<dyn Device>, Track),
    (base, offset, elapsed, active): (u64, u64, u64, bool),
    cancel: &AtomicBool,
    live: Option<&LiveMix>,
) -> io::Result<()> {
    let (pcm, high) = (&mut track.pcm, &mut track.end);
    dev.drain(
        &mut |stamp, data| {
            if cancel.load(Ordering::Acquire) || data.len() % 2 != 0 {
                return Err(io::Error::other("invalid or cancelled PCM packet"));
            }
            let (sample, skip) = mix::packet_slice(stamp, base, data.len());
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
                let dst = &mut pcm[start..start + n];
                let admitted = if let Some(live) = live {
                    live.gate().copy_pcm(stamp, skip, data, dst)
                } else {
                    dst.copy_from_slice(&data[skip..skip + n]);
                    true
                };
                if admitted {
                    *high = (*high).max(start + n);
                }
            }
            Ok(())
        },
        cancel,
    )?;
    if !active {
        dev.reset()?;
        let edge = elapsed as usize * BYTES_MS;
        if track.end > edge {
            track.pcm[edge..track.end].zeroize();
            track.end = edge;
        }
    }
    Ok(())
}

impl Capture {
    pub fn first_frame(&mut self, elapsed: u64) {
        self.first.get_or_insert(elapsed);
    }

    pub fn update(
        &mut self,
        qpc: u64,
        elapsed: u64,
        active: bool,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        if cancel.load(Ordering::Acquire) || elapsed > MAX_DURATION_MS {
            return Err(io::Error::other("invalid audio update"));
        }
        if let Some((base, offset)) = self.segment {
            if !active {
                for slot in [&mut self.sys, &mut self.mic].into_iter().flatten() {
                    slot.0.stop()?;
                }
            }
            if let Some(sys) = self.sys.as_mut() {
                drain_track(sys, (base, offset, elapsed, active), cancel, None)?;
            }
            if let Some(mic) = self.mic.as_mut() {
                drain_track(
                    mic,
                    (base, offset, elapsed, active),
                    cancel,
                    Some(&self.live),
                )?;
            }
            if let Some((map, _)) = self.mic_unmuted.as_mut() {
                let lo = self.last_elapsed;
                if lo < elapsed {
                    mix::mark_open(
                        &mut map[lo as usize..elapsed as usize],
                        &self.live.gate(),
                        base,
                        offset,
                        lo,
                        elapsed,
                    );
                }
            }
            self.last_elapsed = elapsed;
            if !active {
                self.segment = None;
                self.live.clear_vu();
            }
        } else if active {
            mix::start_endpoints(
                self.sys.as_mut().map(|(d, _)| &mut **d),
                self.mic.as_mut().map(|(d, _)| &mut **d),
            )?;
            self.segment = Some((qpc, elapsed));
            self.last_elapsed = elapsed;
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
        if !self.sources.loopback
            && self.sources.microphone
            && !self.live.gate().ever_muted()
            && self
                .mic
                .as_ref()
                .is_some_and(|(_, t)| t.end <= first as usize * BYTES_MS)
        {
            return Err(io::Error::other(
                "microphone returned no timestamped samples",
            ));
        }
        let end_ms = elapsed.max(first + 1) as usize;
        let start = first as usize;
        let bytes = start * BYTES_MS..end_ms * BYTES_MS;
        let masks = self
            .mic_unmuted
            .as_ref()
            .map(|(map, _)| &map[start..end_ms]);
        let mut out = match (self.sys.take(), self.mic.take(), masks) {
            (Some((_, mut sys)), Some((_, mic)), Some(masks)) => {
                mix::mix_marked(&mut sys.pcm[bytes.clone()], &mic.pcm[bytes], masks);
                sys
            }
            (None, Some((_, mut mic)), Some(masks)) => {
                mix::mute_unmarked(&mut mic.pcm[bytes], masks);
                mic
            }
            (Some((_, sys)), None, None) => sys,
            _ => return Err(io::Error::other("invalid audio track configuration")),
        };
        out.origin = first as usize * BYTES_MS;
        out.end = end_ms * BYTES_MS;
        Ok(out)
    }
}
