//! Exact `1/8 ms` fixed-point output timeline mapper preventing browser `< 20ms`
//! animated-GIF slowdown traps and floating-point drift across speed/cut segments.
use crate::record_timeline_edits::{Piece, TimelinePlan};

#[derive(Clone, Debug)]
struct MappedPiece {
    piece: Piece,
    out_start_8th: u64,
}

pub struct OutputTimelineMapper<T> {
    pieces: Vec<MappedPiece>,
    total_out_8th: u64,
    total_out_ms: u32,
    min_step_ms: u32,
    quant_ms: u32,
    emitted_out_ms: u32,
    pending: Option<(T, u32)>,
}

impl<T> OutputTimelineMapper<T> {
    pub fn new(plan: TimelinePlan, min_step_ms: u32, quant_ms: u32) -> Option<Self> {
        if !plan.is_valid_export() || quant_ms == 0 {
            return None;
        }
        let raw_pieces = plan.piecewise_pieces();
        let mut pieces = Vec::with_capacity(raw_pieces.len());
        let mut cursor_8th = 0u64;
        for piece in raw_pieces {
            let dur_8th = piece.output_eighths();
            pieces.push(MappedPiece {
                piece,
                out_start_8th: cursor_8th,
            });
            cursor_8th += dur_8th;
        }
        if cursor_8th == 0 {
            return None;
        }
        let q = u64::from(quant_ms);
        let units = (cursor_8th + q * 4) / (q * 8);
        let min_units = u64::from(min_step_ms.div_ceil(quant_ms).max(1));
        let total_out_ms = u32::try_from(units.max(min_units) * q).ok()?;
        Some(Self {
            pieces,
            total_out_8th: cursor_8th,
            total_out_ms,
            min_step_ms,
            quant_ms,
            emitted_out_ms: 0,
            pending: None,
        })
    }

    pub fn target_duration_ms(&self) -> u32 {
        self.total_out_ms
    }

    pub fn total_output_eighths(&self) -> u64 {
        self.total_out_8th
    }

    pub fn project_span(&self, src_a: u32, src_b: u32) -> Option<[u64; 2]> {
        if src_a >= src_b {
            return None;
        }
        let mut out_min = u64::MAX;
        let mut out_max = 0u64;
        let mut hit = false;
        for mp in &self.pieces {
            let Some(f) = mp.piece.factor else {
                continue;
            };
            let lo = src_a.max(mp.piece.src_start);
            let hi = src_b.min(mp.piece.src_end);
            if lo < hi {
                let scale = u64::from(8 / f);
                let oa = mp.out_start_8th + u64::from(lo - mp.piece.src_start) * scale;
                let ob = mp.out_start_8th + u64::from(hi - mp.piece.src_start) * scale;
                out_min = out_min.min(oa);
                out_max = out_max.max(ob);
                hit = true;
            }
        }
        hit.then_some([out_min, out_max])
    }

    pub fn projects(&self, src_a: u32, src_b: u32) -> bool {
        self.project_span(src_a, src_b).is_some()
    }

    fn quantize_end(&self, out_b_8th: u64) -> u32 {
        let q = u64::from(self.quant_ms);
        let units = (out_b_8th + q * 4) / (q * 8);
        (units * q).min(u64::from(self.total_out_ms)) as u32
    }

    pub fn push<E>(
        &mut self,
        src_a: u32,
        src_b: u32,
        frame: T,
        mut emit: impl FnMut(T, u32, u32) -> Result<(), E>,
    ) -> Result<(), E> {
        let Some([_, out_b_8th]) = self.project_span(src_a, src_b) else {
            return Ok(());
        };
        let end_ms = self.quantize_end(out_b_8th);
        if self.min_step_ms == 0 {
            if end_ms > self.emitted_out_ms {
                let from = self.emitted_out_ms;
                self.emitted_out_ms = end_ms;
                self.pending = None;
                emit(frame, from, end_ms)?;
            } else {
                self.pending = Some((frame, end_ms));
            }
            return Ok(());
        }
        let dur = end_ms.saturating_sub(self.emitted_out_ms);
        let tail = self.total_out_ms.saturating_sub(end_ms);
        if dur >= self.min_step_ms && (tail == 0 || tail >= self.min_step_ms) {
            let from = self.emitted_out_ms;
            self.emitted_out_ms = end_ms;
            self.pending = None;
            emit(frame, from, end_ms)?;
        } else {
            self.pending = Some((frame, end_ms));
        }
        Ok(())
    }

    pub fn finish<E>(
        &mut self,
        mut emit: impl FnMut(T, u32, u32) -> Result<(), E>,
    ) -> Result<(), E> {
        if self.emitted_out_ms < self.total_out_ms {
            if let Some((frame, _)) = self.pending.take() {
                let from = self.emitted_out_ms;
                let to = self.total_out_ms;
                self.emitted_out_ms = to;
                emit(frame, from, to)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "record_timeline_mapper_tests.rs"]
mod tests;
