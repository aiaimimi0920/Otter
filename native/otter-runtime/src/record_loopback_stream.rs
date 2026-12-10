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
    mic_unmuted: [u64; WINDOW_MS],
    last_elapsed: u64,
    base: u64,
    first: Option<u64>,
    segment: Option<(u64, u64)>,
}

fn drain_channel(
    ch: &mut Channel,
    (epoch, offset, base, elapsed, active): (u64, u64, u64, u64, bool),
    cancel: &AtomicBool,
    live: Option<&LiveMix>,
) -> io::Result<()> {
    let pcm = &mut ch.pcm;
    ch.dev.drain(
        &mut |stamp, bytes| {
            if cancel.load(Ordering::Acquire) || bytes.len() % 2 != 0 {
                return Err(io::Error::other("invalid audio packet"));
            }
            let (sample, mut skip) = mix::packet_slice(stamp, epoch, bytes.len());
            if skip == bytes.len() {
                return Ok(());
            }
            let mut relative =
                (i128::from(offset) - i128::from(base)) * BYTES_MS as i128 + sample.max(0) * 2;
            if relative < 0 {
                if live.is_none() {
                    return Err(io::Error::other("late loopback packet"));
                }
                // Delayed microphone packets may straddle an already emitted
                // PCM window. Retain only the suffix that can still be placed.
                skip += (-relative).min((bytes.len() - skip) as i128) as usize;
                relative = 0;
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
                let dst = pcm
                    .get_mut(start..hi)
                    .ok_or_else(|| io::Error::other("audio backlog exceeds bound"))?;
                if let Some(live) = live {
                    live.gate().copy_pcm(stamp, skip, bytes, dst);
                } else {
                    dst.copy_from_slice(&bytes[skip..skip + n]);
                }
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
            mic_unmuted: [0; WINDOW_MS],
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
                let bytes = skip_ms * BYTES_MS..count;
                let masks = &self.mic_unmuted[skip_ms..count_ms];
                match (&mut self.sys, &mut self.mic) {
                    (Some(sys), Some(mic)) => {
                        mix::mix_marked(
                            &mut sys.pcm[bytes.clone()],
                            &mic.pcm[bytes.clone()],
                            masks,
                        );
                        sink(&sys.pcm[bytes])?;
                    }
                    (None, Some(mic)) => {
                        mix::mute_unmarked(&mut mic.pcm[bytes.clone()], masks);
                        sink(&mic.pcm[bytes])?;
                    }
                    (Some(sys), None) => sink(&sys.pcm[bytes])?,
                    (None, None) => return Err(io::Error::other("empty audio stream")),
                }
            }
        }
        for ch in [&mut self.sys, &mut self.mic].into_iter().flatten() {
            ch.shift(count);
        }
        self.mic_unmuted.copy_within(count_ms.., 0);
        self.mic_unmuted[WINDOW_MS - count_ms..].fill(0);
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
            let ctx = (epoch, offset, base, elapsed, active);
            if let Some(ch) = self.sys.as_mut() {
                drain_channel(ch, ctx, cancel, None)?;
            }
            if let Some(ch) = self.mic.as_mut() {
                drain_channel(ch, ctx, cancel, Some(&self.live))?;
            }
            if self.mic.is_some() {
                let lo = self.last_elapsed.max(base);
                let hi = elapsed.min(base + WINDOW_MS as u64);
                if lo < hi {
                    mix::mark_open(
                        &mut self.mic_unmuted[(lo - base) as usize..(hi - base) as usize],
                        &self.live.gate(),
                        epoch,
                        offset,
                        lo,
                        hi,
                    );
                }
            }
            self.last_elapsed = elapsed;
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
