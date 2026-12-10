//! Non-destructive timeline speed-up and cut segment planner (`MAX_SEGMENTS = 8`,
//! non-overlapping sorted spans, idle-span auto-detection, and preview cursor stepping).

pub const MAX_SEGMENTS: usize = 8;
pub const MIN_SEG_MS: u32 = 200;
#[path = "record_timeline_projection.rs"]
mod projection;
pub use projection::{Piece, IDLE_BUFFER_MS, IDLE_MIN_MS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentOp {
    Cut,
    Speed2x,
    Speed4x,
    Speed8x,
}

impl SegmentOp {
    pub fn factor(self) -> Option<u8> {
        match self {
            Self::Cut => None,
            Self::Speed2x => Some(2),
            Self::Speed4x => Some(4),
            Self::Speed8x => Some(8),
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            Self::Speed4x => Self::Speed8x,
            Self::Speed8x => Self::Cut,
            Self::Cut => Self::Speed2x,
            Self::Speed2x => Self::Speed4x,
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Cut => "✂",
            Self::Speed2x => "2×",
            Self::Speed4x => "4×",
            Self::Speed8x => "8×",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelineSegment {
    pub start_ms: u32,
    pub end_ms: u32,
    pub op: SegmentOp,
}

impl TimelineSegment {
    pub const ZERO: Self = Self {
        start_ms: 0,
        end_ms: 0,
        op: SegmentOp::Speed4x,
    };

    pub fn duration_ms(self) -> u32 {
        self.end_ms.saturating_sub(self.start_ms)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimelinePlan {
    pub trim: [u32; 2],
    segments: [TimelineSegment; MAX_SEGMENTS],
    len: u8,
}

impl TimelinePlan {
    pub fn new(start_ms: u32, end_ms: u32) -> Self {
        Self {
            trim: [start_ms, end_ms.max(start_ms)],
            segments: [TimelineSegment::ZERO; MAX_SEGMENTS],
            len: 0,
        }
    }

    pub fn full(duration_ms: u32) -> Self {
        Self::new(0, duration_ms)
    }

    pub fn segments(&self) -> &[TimelineSegment] {
        &self.segments[..usize::from(self.len)]
    }

    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn set_trim(&mut self, start_ms: u32, end_ms: u32) {
        self.trim = [start_ms, end_ms.max(start_ms)];
        let mut kept = 0usize;
        for i in 0..self.len() {
            let mut seg = self.segments[i];
            seg.start_ms = seg.start_ms.max(self.trim[0]);
            seg.end_ms = seg.end_ms.min(self.trim[1]);
            if seg.duration_ms() >= MIN_SEG_MS {
                self.segments[kept] = seg;
                kept += 1;
            }
        }
        for slot in &mut self.segments[kept..] {
            *slot = TimelineSegment::ZERO;
        }
        self.len = kept as u8;
    }

    pub fn upsert_segment(&mut self, start_ms: u32, end_ms: u32, op: SegmentOp) -> Option<usize> {
        let a = start_ms.max(self.trim[0]);
        let b = end_ms.min(self.trim[1]);
        if b.saturating_sub(a) < MIN_SEG_MS {
            return None;
        }
        let mut buf = [TimelineSegment::ZERO; MAX_SEGMENTS + 2];
        let mut count = 0usize;
        let mut inserted_idx = None;
        for &seg in self.segments() {
            if seg.end_ms <= a {
                buf[count] = seg;
                count += 1;
            } else if seg.start_ms >= b {
                if inserted_idx.is_none() {
                    inserted_idx = Some(count);
                    buf[count] = TimelineSegment {
                        start_ms: a,
                        end_ms: b,
                        op,
                    };
                    count += 1;
                }
                buf[count] = seg;
                count += 1;
            } else {
                if a.saturating_sub(seg.start_ms) >= MIN_SEG_MS {
                    buf[count] = TimelineSegment {
                        start_ms: seg.start_ms,
                        end_ms: a,
                        op: seg.op,
                    };
                    count += 1;
                }
                if inserted_idx.is_none() {
                    inserted_idx = Some(count);
                    buf[count] = TimelineSegment {
                        start_ms: a,
                        end_ms: b,
                        op,
                    };
                    count += 1;
                }
                if seg.end_ms.saturating_sub(b) >= MIN_SEG_MS {
                    buf[count] = TimelineSegment {
                        start_ms: b,
                        end_ms: seg.end_ms,
                        op: seg.op,
                    };
                    count += 1;
                }
            }
        }
        if inserted_idx.is_none() {
            inserted_idx = Some(count);
            buf[count] = TimelineSegment {
                start_ms: a,
                end_ms: b,
                op,
            };
            count += 1;
        }
        if count > MAX_SEGMENTS {
            return None;
        }
        self.segments = [TimelineSegment::ZERO; MAX_SEGMENTS];
        self.segments[..count].copy_from_slice(&buf[..count]);
        self.len = count as u8;
        inserted_idx
    }

    pub fn set_op(&mut self, idx: usize, op: SegmentOp) -> bool {
        if idx < self.len() {
            self.segments[idx].op = op;
            true
        } else {
            false
        }
    }

    pub fn remove(&mut self, idx: usize) -> bool {
        let len = self.len();
        if idx >= len {
            return false;
        }
        for i in idx..len - 1 {
            self.segments[i] = self.segments[i + 1];
        }
        self.segments[len - 1] = TimelineSegment::ZERO;
        self.len -= 1;
        true
    }

    pub fn resize_segment(&mut self, idx: usize, new_start: u32, new_end: u32) -> Option<usize> {
        let op = self.segments().get(idx)?.op;
        let mut copy = *self;
        copy.remove(idx);
        let new_idx = copy.upsert_segment(new_start, new_end, op)?;
        *self = copy;
        Some(new_idx)
    }

    pub fn hit_segment(&self, ms: u32) -> Option<usize> {
        self.segments()
            .iter()
            .position(|s| ms >= s.start_ms && ms < s.end_ms)
    }
}

#[cfg(test)]
#[path = "record_timeline_edits_tests.rs"]
mod tests;
