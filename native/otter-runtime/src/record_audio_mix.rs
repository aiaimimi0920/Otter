//! Opt-in dual-source WASAPI mixing (`AudioSources`), lock-free atomic mic
//! mute/VU state (`LiveMix`), `-3.01 dB` soft-knee limiter, and 64-bucket waveform.
use super::Source;
use std::sync::{
    atomic::{AtomicU16, AtomicU64, Ordering},
    Arc,
};

pub const WAVEFORM_BUCKETS: usize = 64;
const MINUS_3DB_Q15: i32 = 23_170; // round(32768 / sqrt(2))
const KNEE_THRESHOLD: i32 = 28_672;
const KNEE_HEADROOM: i32 = 4_095;
const KNEE_SCALE: i32 = 4_096;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct AudioSources {
    pub loopback: bool,
    pub microphone: bool,
}

impl AudioSources {
    pub fn any(self) -> bool {
        self.loopback || self.microphone
    }

    pub fn dual(self) -> bool {
        self.loopback && self.microphone
    }

    pub fn from_source(source: Source) -> Self {
        match source {
            Source::Silent => Self::default(),
            Source::Loopback => Self {
                loopback: true,
                microphone: false,
            },
            Source::Microphone => Self {
                loopback: false,
                microphone: true,
            },
        }
    }

    pub fn to_legacy_source(self) -> Source {
        match (self.loopback, self.microphone) {
            (true, _) => Source::Loopback,
            (false, true) => Source::Microphone,
            (false, false) => Source::Silent,
        }
    }
}

#[derive(Clone, Default)]
pub struct LiveMix {
    mic_open_since: Arc<AtomicU64>,
    mic_vu: Arc<AtomicU16>,
}

impl LiveMix {
    pub fn is_mic_muted(&self) -> bool {
        self.mic_gate() == u64::MAX
    }

    pub fn set_mic_muted(&self, muted: bool) {
        // The WASAPI timestamp clock distinguishes old queued packets after unmute.
        let stamp = if muted {
            u64::MAX
        } else {
            super::now().unwrap_or(u64::MAX)
        };
        self.mic_open_since.store(stamp, Ordering::Release);
        if muted {
            self.clear_vu();
        }
    }

    pub(super) fn mic_gate(&self) -> u64 {
        self.mic_open_since.load(Ordering::Acquire)
    }

    pub fn vu(&self) -> u16 {
        if self.is_mic_muted() {
            0
        } else {
            self.mic_vu.load(Ordering::Relaxed)
        }
    }

    pub fn clear_vu(&self) {
        self.mic_vu.store(0, Ordering::Relaxed);
    }

    pub fn update_vu_from_pcm(&self, pcm: &[u8]) {
        if self.is_mic_muted() {
            self.clear_vu();
            return;
        }
        let mut peak = 0u32;
        for s in pcm.chunks_exact(2) {
            let amp = i32::from(i16::from_le_bytes([s[0], s[1]])).unsigned_abs();
            if amp > peak {
                peak = amp;
            }
        }
        let norm = ((peak * 1000) / 32_767).min(1000) as u16;
        if !self.is_mic_muted() {
            self.mic_vu.store(norm, Ordering::Relaxed);
        }
    }
}

#[inline]
pub fn soft_limit(sample: i32) -> i16 {
    let abs = sample.unsigned_abs() as i64;
    if abs <= i64::from(KNEE_THRESHOLD) {
        return sample as i16;
    }
    let excess = abs - i64::from(KNEE_THRESHOLD);
    let compressed = (excess * i64::from(KNEE_HEADROOM)) / (excess + i64::from(KNEE_SCALE));
    let mag = (i64::from(KNEE_THRESHOLD) + compressed).min(32_767) as i16;
    if sample < 0 {
        -mag
    } else {
        mag
    }
}

#[inline]
pub fn mix_sample(sys: i16, mic: i16, dual_active: bool) -> i16 {
    if !dual_active {
        return sys.saturating_add(mic);
    }
    let mixed = (i32::from(sys) * MINUS_3DB_Q15 + i32::from(mic) * MINUS_3DB_Q15) >> 15;
    soft_limit(mixed)
}

pub fn mix_slice(sys: Option<&[u8]>, mic: Option<&[u8]>, mic_muted: bool, dst: &mut [u8]) {
    let eff_mic = mic.filter(|_| !mic_muted);
    match (sys, eff_mic) {
        (None, None) => dst.fill(0),
        (Some(s), None) => {
            let n = s.len().min(dst.len());
            dst[..n].copy_from_slice(&s[..n]);
            dst[n..].fill(0);
        }
        (None, Some(m)) => {
            let n = m.len().min(dst.len());
            dst[..n].copy_from_slice(&m[..n]);
            dst[n..].fill(0);
        }
        (Some(s), Some(m)) => {
            let pairs = dst.len() / 2;
            for i in 0..pairs {
                let sv = s
                    .get(i * 2..i * 2 + 2)
                    .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]));
                let mv = m
                    .get(i * 2..i * 2 + 2)
                    .map_or(0, |b| i16::from_le_bytes([b[0], b[1]]));
                let out = mix_sample(sv, mv, true).to_le_bytes();
                dst[i * 2] = out[0];
                dst[i * 2 + 1] = out[1];
            }
        }
    }
}

pub fn mix_in_place(sys: &mut [u8], mic: &[u8]) {
    for (sb, mb) in sys.chunks_exact_mut(2).zip(mic.chunks_exact(2)) {
        let sv = i16::from_le_bytes([sb[0], sb[1]]);
        let mv = i16::from_le_bytes([mb[0], mb[1]]);
        sb.copy_from_slice(&mix_sample(sv, mv, true).to_le_bytes());
    }
}

pub(super) fn start_endpoints(
    mut sys: Option<&mut (dyn super::Device + '_)>,
    mic: Option<&mut (dyn super::Device + '_)>,
) -> std::io::Result<()> {
    if let Some(d) = &mut sys {
        d.start()?;
    }
    if let Some(d) = mic {
        if let Err(e) = d.start() {
            if let Some(sd) = sys {
                let _ = sd.stop();
            }
            return Err(e);
        }
    }
    Ok(())
}

pub(super) fn packet_slice(stamp: u64, epoch: u64, len: usize) -> (i128, usize) {
    let sample = ((i128::from(stamp) - i128::from(epoch)) * 48_000).div_euclid(10_000_000);
    let skip = (-sample).clamp(0, (len / 2) as i128) as usize * 2;
    (sample, skip)
}

pub fn extract_waveform(pcm: &[u8]) -> [u8; WAVEFORM_BUCKETS] {
    let mut out = [0u8; WAVEFORM_BUCKETS];
    let samples = pcm.len() / 2;
    if samples == 0 {
        return out;
    }
    for (idx, bucket) in out.iter_mut().enumerate() {
        let start = idx * samples / WAVEFORM_BUCKETS;
        let end = ((idx + 1) * samples / WAVEFORM_BUCKETS)
            .max(start + 1)
            .min(samples);
        let mut peak = 0u32;
        for s in pcm[start * 2..end * 2].chunks_exact(2) {
            let amp = i32::from(i16::from_le_bytes([s[0], s[1]])).unsigned_abs();
            if amp > peak {
                peak = amp;
            }
        }
        *bucket = ((peak * 255) / 32_767).min(255) as u8;
    }
    out
}

#[cfg(test)]
#[path = "record_audio_mix_tests.rs"]
mod tests;
