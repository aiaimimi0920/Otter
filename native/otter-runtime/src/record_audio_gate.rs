//! Shared timestamped microphone gate for the editable and streaming recorders.
use std::{collections::VecDeque, ops::Range};
use zeroize::Zeroize;

const MAX_TRANSITIONS: usize = 128;
const SAMPLES_MS: usize = 48;
const FULL: u64 = (1 << SAMPLES_MS) - 1;

#[derive(Default)]
pub(in crate::record_session::audio) struct Gate {
    edges: VecDeque<(u64, bool)>,
    floor_muted: bool,
    floor: u64,
    clock_missing: bool,
    ever_muted: bool,
    pub(super) vu: u16,
}

impl Gate {
    pub(in crate::record_session::audio) fn muted(&self) -> bool {
        self.clock_missing || self.edges.back().map_or(self.floor_muted, |edge| edge.1)
    }

    pub(in crate::record_session::audio) fn ever_muted(&self) -> bool {
        self.ever_muted
    }

    pub(super) fn set(&mut self, muted: bool, stamp: Option<u64>) {
        self.ever_muted |= muted;
        let Some(stamp) =
            stamp.filter(|&stamp| stamp >= self.edges.back().map_or(self.floor, |edge| edge.0))
        else {
            // We cannot locate the boundary. Do not admit even queued samples
            // until there is a new, known unmute timestamp.
            self.clock_missing = true;
            self.ever_muted = true;
            self.edges.clear();
            self.floor_muted = true;
            self.vu = 0;
            return;
        };
        if self.muted() == muted && !self.clock_missing {
            return;
        }
        self.clock_missing = false;
        self.vu = 0;
        if self.edges.len() == MAX_TRANSITIONS {
            let (old, value) = self.edges.pop_front().expect("full gate history");
            self.floor = old;
            self.floor_muted = value;
        }
        self.edges.push_back((stamp, muted));
    }

    pub(super) fn update_vu(&mut self, pcm: &[u8]) {
        if self.muted() {
            return;
        }
        let peak = pcm
            .chunks_exact(2)
            .map(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs())
            .max()
            .unwrap_or(0);
        self.vu = (u32::from(peak) * 1000 / 32_767).min(1000) as u16;
    }

    /// Only samples wholly inside an open interval are admitted. At a
    /// fractional boundary mute rounds down and unmute rounds up.
    fn for_open(&self, stamp: u64, range: Range<usize>, mut visit: impl FnMut(Range<usize>, bool)) {
        if range.is_empty() || self.clock_missing {
            return;
        }
        let index = |edge: u64, ceil: bool| {
            let scaled = (i128::from(edge) - i128::from(stamp)) * 48_000;
            let rounded = (scaled + if ceil { 9_999_999 } else { 0 }).div_euclid(10_000_000);
            rounded.clamp(range.start as i128, range.end as i128) as usize
        };
        let mut start = index(self.floor, true);
        let mut open = !self.floor_muted;
        for &(edge, muted) in &self.edges {
            let at = index(edge, !muted);
            if open && muted && start < at {
                visit(start..at, false);
            }
            if !open && !muted {
                start = at;
            }
            open = !muted;
        }
        if open && start < range.end {
            visit(start..range.end, true);
        }
    }

    pub(in crate::record_session::audio) fn copy_pcm(
        &mut self,
        stamp: u64,
        skip: usize,
        src: &[u8],
        dst: &mut [u8],
    ) -> bool {
        let mut latest = None;
        let mut copied = 0;
        self.for_open(stamp, skip / 2..(skip + dst.len()) / 2, |r, current| {
            let bytes = 2 * r.start..2 * r.end;
            let open = &src[bytes.clone()];
            // Erase rejected samples even if a previous packet occupied the
            // same timeline range. Valid packets still take one bulk copy.
            dst[copied..bytes.start - skip].zeroize();
            dst[bytes.start - skip..bytes.end - skip].copy_from_slice(open);
            copied = bytes.end - skip;
            if current {
                latest = Some(open);
            }
        });
        dst[copied..].zeroize();
        if let Some(open) = latest {
            self.update_vu(open);
        }
        copied != 0
    }
}

/// Store one sample-accurate open mask per millisecond. Most writes are whole
/// runs; boundary milliseconds alone require bit operations.
pub(in crate::record_session::audio) fn mark_open(
    map: &mut [u64],
    gate: &Gate,
    epoch: u64,
    offset: u64,
    start: u64,
    end: u64,
) {
    debug_assert!(offset <= start && start <= end && end - start == map.len() as u64);
    let lo = (start - offset) as usize * SAMPLES_MS;
    let hi = (end - offset) as usize * SAMPLES_MS;
    gate.for_open(epoch, lo..hi, |r, _| {
        let (a, b) = (r.start - lo, r.end - lo);
        let first = a / SAMPLES_MS;
        let last = (b - 1) / SAMPLES_MS;
        let left = FULL & (u64::MAX << (a % SAMPLES_MS));
        let right = FULL >> (SAMPLES_MS - 1 - (b - 1) % SAMPLES_MS);
        if first == last {
            map[first] |= left & right;
        } else {
            map[first] |= left;
            map[first + 1..last].fill(FULL);
            map[last] |= right;
        }
    });
}

pub(in crate::record_session::audio) fn mix_marked(sys: &mut [u8], mic: &[u8], masks: &[u64]) {
    for ((sys, mic), &mask) in sys
        .chunks_exact_mut(96)
        .zip(mic.chunks_exact(96))
        .zip(masks)
    {
        match mask {
            0 => {}
            FULL => super::mix_in_place(sys, mic),
            _ => {
                for (i, (sys, mic)) in sys.chunks_exact_mut(2).zip(mic.chunks_exact(2)).enumerate()
                {
                    if mask & (1 << i) != 0 {
                        super::mix_in_place(sys, mic);
                    }
                }
            }
        }
    }
}

pub(in crate::record_session::audio) fn mute_unmarked(mic: &mut [u8], masks: &[u64]) {
    for (pcm, &mask) in mic.chunks_exact_mut(96).zip(masks) {
        match mask {
            FULL => {}
            0 => pcm.zeroize(),
            _ => {
                for (i, sample) in pcm.chunks_exact_mut(2).enumerate() {
                    if mask & (1 << i) == 0 {
                        sample.zeroize();
                    }
                }
            }
        }
    }
}
