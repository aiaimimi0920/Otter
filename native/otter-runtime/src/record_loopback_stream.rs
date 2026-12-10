//! Held PCM is bounded independently of movie length (`2000ms` sliding window).
//! Supports system audio, microphone, or `-3 dB` soft-limited dual-track mix.
use super::*;
use zeroize::Zeroize;

const WINDOW_MS: usize = 2_000;

struct Channel {
    dev: Box<dyn Device>,
    pcm: Zeroizing<Vec<u8>>,
    _lease: crate::byte_budget::Lease,
}

impl Channel {
    fn new(dev: Box<dyn Device>) -> io::Result<Self> {
        let lease = crate::pixels::reserve(WINDOW_MS * BYTES_MS)
            .ok_or_else(|| io::Error::other("recording PCM budget"))?;
        Ok(Self {
            dev,
            pcm: Zeroizing::new(vec![0; WINDOW_MS * BYTES_MS]),
            _lease: lease,
        })
    }

    fn shift(&mut self, count: usize) {
        self.pcm.copy_within(count.., 0);
        let tail = self.pcm.len() - count;
        self.pcm[tail..].zeroize();
    }
}

pub struct Loopback {
    live: LiveMix,
    sys: Option<Channel>,
    mic: Option<Channel>,
    mic_unmuted: [bool; WINDOW_MS],
    last_elapsed: u64,
    base: u64,
    first: Option<u64>,
    segment: Option<(u64, u64)>,
}

fn drain_channel(
    ch: &mut Channel,
    (epoch, offset, base, elapsed, active): (u64, u64, u64, u64, bool),
    cancel: &AtomicBool,
    mute_vu: Option<(&LiveMix, u64)>,
) -> io::Result<()> {
    let muted = mute_vu.is_some_and(|(_, gate)| gate == u64::MAX);
    if muted {
        if let Some((live, _)) = mute_vu {
            live.clear_vu();
        }
    }
    let pcm = &mut ch.pcm;
    ch.dev.drain(
        &mut |stamp, bytes| {
            if cancel.load(Ordering::Acquire) || bytes.len() % 2 != 0 {
                return Err(io::Error::other("invalid audio packet"));
            }
            if let Some((live, gate)) = mute_vu {
                if muted || stamp < gate || live.mic_gate() != gate {
                    return Ok(());
                }
                live.update_vu_from_pcm(bytes);
            }
            let (sample, skip) = mix::packet_slice(stamp, epoch, bytes.len());
            if skip == bytes.len() {
                return Ok(());
            }
            let relative = (i128::from(offset) - i128::from(base)) * 96 + sample.max(0) * 2;
            if relative < 0 {
                return Err(io::Error::other("late loopback packet"));
            }
            let start = usize::try_from(relative).map_err(io::Error::other)?;
            let end = if active {
                pcm.len()
            } else {
                elapsed.saturating_sub(base) as usize * BYTES_MS
            };
            let n = if active {
                bytes.len() - skip
            } else {
                (bytes.len() - skip).min(end.saturating_sub(start))
            };
            if n > 0 {
                let hi = start
                    .checked_add(n)
                    .ok_or_else(|| io::Error::other("audio extent"))?;
                pcm.get_mut(start..hi)
                    .ok_or_else(|| io::Error::other("audio backlog exceeds bound"))?
                    .copy_from_slice(&bytes[skip..skip + n]);
            }
            Ok(())
        },
        cancel,
    )
}

impl Loopback {
    pub(super) fn open(
        sources: AudioSources,
        live: LiveMix,
        factory: &mut impl FnMut(Source) -> io::Result<Box<dyn Device>>,
    ) -> io::Result<Self> {
        let sys = sources
            .loopback
            .then(|| Channel::new(factory(Source::Loopback)?))
            .transpose()?;
        let mic = sources
            .microphone
            .then(|| Channel::new(factory(Source::Microphone)?))
            .transpose()?;
        Ok(Self::with_channels(live, sys, mic))
    }

    pub(super) fn finish(
        mut self,
        end: u64,
        sink: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.segment.is_some() || self.first.is_none() {
            return Err(io::Error::other("unsealed loopback stream"));
        }
        self.flush(end, sink)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn new(device: Box<dyn Device>) -> io::Result<Self> {
        Ok(Self::with_channels(
            LiveMix::default(),
            Some(Channel::new(device)?),
            None,
        ))
    }

    fn with_channels(live: LiveMix, sys: Option<Channel>, mic: Option<Channel>) -> Self {
        Self {
            live,
            sys,
            mic,
            mic_unmuted: [false; WINDOW_MS],
            last_elapsed: 0,
            base: 0,
            first: None,
            segment: None,
        }
    }

    pub(super) fn first_frame(&mut self, elapsed: u64) {
        self.first.get_or_insert(elapsed);
    }

    fn flush(
        &mut self,
        until: u64,
        mut sink: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let count_ms = until
            .checked_sub(self.base)
            .filter(|&v| v <= WINDOW_MS as u64)
            .ok_or_else(|| io::Error::other("loopback timing window exceeded"))?
            as usize;
        let count = count_ms * BYTES_MS;
        if let Some(first) = self.first {
            let skip_ms = (first.clamp(self.base, until) - self.base) as usize;
            if skip_ms < count_ms {
                if let (Some(sys), Some(mic)) = (self.sys.as_mut(), self.mic.as_ref()) {
                    for ms in skip_ms..count_ms {
                        if self.mic_unmuted[ms] {
                            let (lo, hi) = (ms * BYTES_MS, (ms + 1) * BYTES_MS);
                            mix::mix_in_place(&mut sys.pcm[lo..hi], &mic.pcm[lo..hi]);
                        }
                    }
                }
                if let Some(ch) = self.sys.as_ref().or(self.mic.as_ref()) {
                    sink(&ch.pcm[skip_ms * BYTES_MS..count])?;
                }
            }
        }
        for ch in [&mut self.sys, &mut self.mic].into_iter().flatten() {
            ch.shift(count);
        }
        self.mic_unmuted.copy_within(count_ms.., 0);
        self.mic_unmuted[WINDOW_MS - count_ms..].fill(false);
        self.base = until;
        Ok(())
    }

    pub(super) fn update(
        &mut self,
        qpc: u64,
        elapsed: u64,
        active: bool,
        cancel: &AtomicBool,
        sink: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if cancel.load(Ordering::Acquire) || elapsed > MAX_DURATION_MS {
            return Err(io::Error::other("invalid loopback session"));
        }
        if !active && self.segment.is_none() && self.base == elapsed {
            return Ok(());
        }
        if let Some((epoch, offset)) = self.segment {
            if !active {
                for ch in [&mut self.sys, &mut self.mic].into_iter().flatten() {
                    ch.dev.stop()?;
                }
            }
            let base = self.base;
            let gate = self.live.mic_gate();
            if gate != u64::MAX && self.sys.is_some() && self.mic.is_some() {
                let (lo, hi) = (
                    self.last_elapsed.saturating_sub(base) as usize,
                    (elapsed.saturating_sub(base) as usize).min(WINDOW_MS),
                );
                if lo < hi {
                    self.mic_unmuted[lo..hi].fill(true);
                }
            }
            self.last_elapsed = elapsed;
            let ctx = (epoch, offset, base, elapsed, active);
            if let Some(ch) = self.sys.as_mut() {
                drain_channel(ch, ctx, cancel, None)?;
            }
            if let Some(ch) = self.mic.as_mut() {
                drain_channel(ch, ctx, cancel, Some((&self.live, gate)))?;
            }
            if !active {
                for ch in [&mut self.sys, &mut self.mic].into_iter().flatten() {
                    ch.dev.reset()?;
                }
                self.segment = None;
                self.live.clear_vu();
            }
        } else if active {
            mix::start_endpoints(
                self.sys.as_mut().map(|c| &mut *c.dev),
                self.mic.as_mut().map(|c| &mut *c.dev),
            )?;
            self.segment = Some((qpc, elapsed));
            self.last_elapsed = elapsed;
        }
        if !active || elapsed.saturating_sub(self.base) >= 500 {
            let until = if active {
                elapsed.saturating_sub(250)
            } else {
                elapsed
            };
            self.flush(until, sink)?;
            if !active {
                for ch in [&mut self.sys, &mut self.mic].into_iter().flatten() {
                    ch.pcm.as_mut_slice().zeroize();
                }
            }
        }
        Ok(())
    }
}
