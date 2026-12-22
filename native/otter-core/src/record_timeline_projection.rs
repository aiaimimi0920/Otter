//! Piecewise output timing, idle detection and playback for a validated draft.
use super::{SegmentOp, TimelinePlan, MAX_SEGMENTS, MIN_SEG_MS};

pub const IDLE_MIN_MS: u32 = 2_000;
pub const IDLE_BUFFER_MS: u32 = 150;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub src_start: u32,
    pub src_end: u32,
    pub factor: Option<u8>,
}

impl Piece {
    pub fn output_eighths(self) -> u64 {
        match self.factor {
            Some(f) => u64::from(self.src_end.saturating_sub(self.src_start)) * u64::from(8 / f),
            None => 0,
        }
    }
}

impl TimelinePlan {
    pub fn piecewise_pieces(&self) -> Vec<Piece> {
        if self.trim[0] >= self.trim[1] {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(self.len() * 2 + 1);
        let mut cursor = self.trim[0];
        for &seg in self.segments() {
            let sa = seg.start_ms.max(self.trim[0]);
            let sb = seg.end_ms.min(self.trim[1]);
            if sa > cursor {
                out.push(Piece {
                    src_start: cursor,
                    src_end: sa,
                    factor: Some(1),
                });
            }
            if sb > sa {
                out.push(Piece {
                    src_start: sa,
                    src_end: sb,
                    factor: seg.op.factor(),
                });
                cursor = sb;
            }
        }
        if cursor < self.trim[1] {
            out.push(Piece {
                src_start: cursor,
                src_end: self.trim[1],
                factor: Some(1),
            });
        }
        out
    }

    pub fn raw_duration_ms(&self) -> u32 {
        self.trim[1].saturating_sub(self.trim[0])
    }

    pub fn output_duration_eighths(&self) -> u64 {
        self.piecewise_pieces()
            .into_iter()
            .map(Piece::output_eighths)
            .sum()
    }

    pub fn output_duration_ms(&self) -> u32 {
        let eighths = self.output_duration_eighths();
        if eighths == 0 {
            0
        } else {
            ((eighths + 4) / 8).max(1) as u32
        }
    }

    pub fn saved_percent(&self) -> u32 {
        let raw = self.raw_duration_ms();
        let out = self.output_duration_ms();
        if raw == 0 || out >= raw {
            0
        } else {
            ((u64::from(raw - out) * 100 + u64::from(raw) / 2) / u64::from(raw)) as u32
        }
    }

    pub fn is_valid_export(&self) -> bool {
        self.trim[0] < self.trim[1] && self.output_duration_eighths() > 0
    }

    pub fn auto_detect_idle(idle_spans: &[[u32; 2]], trim: [u32; 2]) -> Self {
        let mut plan = Self::new(trim[0], trim[1]);
        plan.add_idle_speeds(idle_spans);
        plan
    }

    /// Fill only unedited gaps. Explicit cuts and chosen speeds take precedence.
    pub fn add_idle_speeds(&mut self, idle_spans: &[[u32; 2]]) -> Option<u32> {
        let mut first = None;
        let trim = self.trim;
        for &[s, e] in idle_spans {
            if self.len() == MAX_SEGMENTS {
                break;
            }
            let a = s.max(trim[0]);
            let b = e.min(trim[1]);
            if b.saturating_sub(a) < IDLE_MIN_MS {
                continue;
            }
            let sa = a.saturating_add(IDLE_BUFFER_MS);
            let sb = b.saturating_sub(IDLE_BUFFER_MS);
            for gap in self
                .piecewise_pieces()
                .into_iter()
                .filter(|p| p.factor == Some(1))
            {
                let start = sa.max(gap.src_start);
                let end = sb.min(gap.src_end);
                if end.saturating_sub(start) >= MIN_SEG_MS
                    && self
                        .upsert_segment(start, end, SegmentOp::Speed4x)
                        .is_some()
                {
                    first.get_or_insert(start);
                    if self.len() == MAX_SEGMENTS {
                        break;
                    }
                }
            }
        }
        first
    }

    pub fn clear_speeds(&mut self) {
        for idx in (0..self.len()).rev() {
            if self.segments()[idx].op != SegmentOp::Cut {
                self.remove(idx);
            }
        }
    }

    pub fn advance_preview_cursor(&self, cur_ms: u32, tick_ms: u32) -> u32 {
        let pieces = self.piecewise_pieces();
        let Some(first_visible) = pieces
            .iter()
            .find(|p| p.factor.is_some())
            .map(|p| p.src_start)
        else {
            return self.trim[0];
        };
        let mut budget = u64::from(tick_ms.max(1)) * 8;
        let mut pos = cur_ms.clamp(self.trim[0], self.trim[1]);
        for p in &pieces {
            if p.src_end <= pos {
                continue;
            }
            let at = pos.max(p.src_start);
            let Some(f) = p.factor else {
                pos = p.src_end;
                continue;
            };
            let per_ms = u64::from(8 / f);
            let avail = u64::from(p.src_end - at) * per_ms;
            if budget < avail {
                return at + (budget / per_ms) as u32;
            }
            budget -= avail;
            pos = p.src_end;
        }
        first_visible
    }
}
