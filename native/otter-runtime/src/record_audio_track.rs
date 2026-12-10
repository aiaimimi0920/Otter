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
    mic_unmuted: Option<(Zeroizing<Vec<u8>>, crate::byte_budget::Lease)>,
    mic_muted_seen: bool,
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
    let mic_unmuted = if sources.dual() {
        let size = MAX_DURATION_MS as usize;
        let lease =
            crate::pixels::reserve(size).ok_or_else(|| io::Error::other("recording mix budget"))?;
        Some((Zeroizing::new(vec![0; size]), lease))
    } else {
        None
    };
    Ok(Some(Capture {
        sources,
        live,
        sys,
        mic,
        mic_unmuted,
        mic_muted_seen: false,
        last_elapsed: 0,
        segment: None,
        first: None,
    }))
}

fn drain_track(
    (dev, track): &mut (Box<dyn Device>, Track),
    (base, offset, elapsed, active): (u64, u64, u64, bool),
    cancel: &AtomicBool,
    mute_vu: Option<(&LiveMix, u64)>,
) -> io::Result<()> {
    let muted = mute_vu.is_some_and(|(_, gate)| gate == u64::MAX);
    if muted {
        if let Some((live, _)) = mute_vu {
            live.clear_vu();
        }
    }
    let (pcm, high) = (&mut track.pcm, &mut track.end);
    dev.drain(
        &mut |stamp, data| {
            if cancel.load(Ordering::Acquire) || data.len() % 2 != 0 {
                return Err(io::Error::other("invalid or cancelled PCM packet"));
            }
            if let Some((live, gate)) = mute_vu {
                if muted || stamp < gate || live.mic_gate() != gate {
                    return Ok(());
                }
                live.update_vu_from_pcm(data);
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
                pcm[start..start + n].copy_from_slice(&data[skip..skip + n]);
                *high = (*high).max(start + n);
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
            let gate = self.live.mic_gate();
            if gate == u64::MAX {
                self.mic_muted_seen = true;
            } else if let Some((map, _)) = self.mic_unmuted.as_mut() {
                let (lo, hi) = (
                    (self.last_elapsed as usize).min(map.len()),
                    (elapsed as usize).min(map.len()),
                );
                if lo < hi {
                    map[lo..hi].fill(1);
                }
            }
            self.last_elapsed = elapsed;
            if let Some(sys) = self.sys.as_mut() {
                drain_track(sys, (base, offset, elapsed, active), cancel, None)?;
            }
            if let Some(mic) = self.mic.as_mut() {
                drain_track(
                    mic,
                    (base, offset, elapsed, active),
                    cancel,
                    Some((&self.live, gate)),
                )?;
            }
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
            && !self.mic_muted_seen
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
        let mut out = match (self.sys.take(), self.mic.take()) {
            (Some((_, mut sys)), Some((_, mic))) => {
                if let Some((map, _lease)) = self.mic_unmuted.take() {
                    for ms in first as usize..end_ms {
                        if map[ms] != 0 {
                            let (lo, hi) = (ms * BYTES_MS, (ms + 1) * BYTES_MS);
                            mix::mix_in_place(&mut sys.pcm[lo..hi], &mic.pcm[lo..hi]);
                        }
                    }
                }
                sys
            }
            (Some((_, sys)), None) | (None, Some((_, sys))) => sys,
            (None, None) => return Err(io::Error::other("empty audio timeline")),
        };
        out.origin = first as usize * BYTES_MS;
        out.end = end_ms * BYTES_MS;
        Ok(out)
    }
}
