//! Held PCM is bounded independently of movie length. Commit on the same
//! active-time clock as video, retaining a short tail for late WASAPI packets.
use super::*;
use crate::record_session::Session;

const WINDOW_MS: usize = 2_000;
pub enum Input {
    Editable(Capture),
    Direct(Loopback),
}
pub struct Loopback {
    device: Box<dyn Device>,
    pcm: Zeroizing<Vec<u8>>,
    base: u64,
    first: Option<u64>,
    segment: Option<(u64, u64)>,
    _lease: crate::byte_budget::Lease,
}
impl Input {
    pub fn open(source: Source, direct: bool) -> io::Result<Option<Self>> {
        Self::with_device(source, direct, wasapi::open)
    }
    pub(super) fn with_device(
        source: Source,
        direct: bool,
        device: impl FnOnce(Source) -> io::Result<Box<dyn Device>>,
    ) -> io::Result<Option<Self>> {
        if !direct || source == Source::Silent {
            return open_with(source, device).map(|v| v.map(Self::Editable));
        }
        if source != Source::Loopback {
            return Err(io::Error::other(
                "direct audio requires explicit system sound",
            ));
        }
        Ok(Some(Self::Direct(Loopback::new(device(source)?)?)))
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
            Self::Direct(mut c) => {
                if c.segment.is_some() || c.first.is_none() {
                    return Err(io::Error::other("unsealed loopback stream"));
                }
                c.flush(end, |buf| s.pcm(buf))?;
                Ok(None)
            }
        }
    }
}
impl Loopback {
    pub(super) fn new(device: Box<dyn Device>) -> io::Result<Self> {
        let lease = crate::pixels::reserve(WINDOW_MS * BYTES_MS)
            .ok_or_else(|| io::Error::other("recording PCM budget"))?;
        Ok(Self {
            device,
            pcm: Zeroizing::new(vec![0; WINDOW_MS * BYTES_MS]),
            base: 0,
            first: None,
            segment: None,
            _lease: lease,
        })
    }
    pub(super) fn first_frame(&mut self, elapsed: u64) {
        self.first.get_or_insert(elapsed);
    }
    fn flush(
        &mut self,
        until: u64,
        mut sink: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let count = until
            .checked_sub(self.base)
            .filter(|&v| v <= WINDOW_MS as u64)
            .ok_or_else(|| io::Error::other("loopback timing window exceeded"))?
            as usize
            * BYTES_MS;
        if let Some(first) = self.first {
            let skip = first.clamp(self.base, until) - self.base;
            if (skip as usize) * BYTES_MS < count {
                sink(&self.pcm[skip as usize * BYTES_MS..count])?;
            }
        }
        self.pcm.copy_within(count.., 0);
        let tail = self.pcm.len() - count;
        self.pcm[tail..].fill(0);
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
        if cancel.load(Ordering::Acquire) || elapsed > 600_000 {
            return Err(io::Error::other("invalid loopback session"));
        }
        if !active && self.segment.is_none() && self.base == elapsed {
            // Already drained and erased on the pause edge; idle worker ticks
            // must not repeatedly move/clear the whole PCM window.
            return Ok(());
        }
        if let Some((epoch, offset)) = self.segment {
            if !active {
                self.device.stop()?;
            }
            let base = self.base;
            let pcm = &mut self.pcm;
            self.device.drain(
                &mut |stamp, bytes| {
                    if cancel.load(Ordering::Acquire) || bytes.len() % 2 != 0 {
                        return Err(io::Error::other("invalid audio packet"));
                    }
                    // Negative sub-sample offsets are BEFORE this grant/segment.
                    // Truncation towards zero would retain one pre-edge sample.
                    let sample =
                        ((i128::from(stamp) - i128::from(epoch)) * 48_000).div_euclid(10_000_000);
                    let skip = (-sample).clamp(0, (bytes.len() / 2) as i128) as usize * 2;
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
                        pcm.get_mut(
                            start
                                ..start
                                    .checked_add(n)
                                    .ok_or_else(|| io::Error::other("audio extent"))?,
                        )
                        .ok_or_else(|| io::Error::other("audio backlog exceeds bound"))?
                        .copy_from_slice(&bytes[skip..skip + n]);
                    }
                    Ok(())
                },
                cancel,
            )?;
            if !active {
                self.device.reset()?;
                self.segment = None;
            }
        } else if active {
            self.device.start()?;
            self.segment = Some((qpc, elapsed));
        }
        if !active || elapsed.saturating_sub(self.base) >= 500 {
            self.flush(
                if active {
                    elapsed.saturating_sub(250)
                } else {
                    elapsed
                },
                sink,
            )?;
            if !active {
                self.pcm.fill(0);
            }
        }
        Ok(())
    }
}
