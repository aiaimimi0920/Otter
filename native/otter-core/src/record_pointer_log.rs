//! Privacy-strict, bounded pointer telemetry log recorded only during active non-paused intervals.
//! Stores ONLY coordinates relative to the capture viewport, monotonic active `t_ms`, and mouse
//! button state and pan times — never desktop origins, keystrokes, titles, UIA or clipboard data.
use crate::{
    record_auto_zoom::{ZoomPlan, ZoomSegment, MAX_ZOOM_SEGMENTS},
    record_burnin_model::RippleButton,
    record_timeline_edits::TimelinePlan,
};

pub const MAX_POINTER_SAMPLES: usize = 18_000;
pub const MAX_CLICK_EVENTS: usize = 2_048;
pub const MIN_SAMPLE_INTERVAL_MS: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerSample {
    pub t_ms: u32,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClickEvent {
    pub t_ms: u32,
    pub x: f32,
    pub y: f32,
    pub button: RippleButton,
    pub is_down: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointerLog {
    pub viewport: [u32; 2],
    samples: Vec<PointerSample>,
    clicks: Vec<ClickEvent>,
    // Half-open intervals in active time. Never store absolute monitor coordinates.
    pans: Vec<[u32; 2]>,
}

impl PointerLog {
    pub fn new(viewport: [u32; 2]) -> Self {
        Self {
            viewport,
            samples: Vec::new(),
            clicks: Vec::new(),
            pans: Vec::new(),
        }
    }

    pub fn samples(&self) -> &[PointerSample] {
        &self.samples
    }

    pub fn clicks(&self) -> &[ClickEvent] {
        &self.clicks
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty() && self.clicks.is_empty()
    }

    pub fn clear(&mut self) {
        self.samples.clear();
        self.clicks.clear();
        self.pans.clear();
    }

    /// Merge consecutive moving frames, allowing a zoom spring to settle before a pan
    /// and the follow camera to stop before targeting the next stationary click.
    pub fn mark_pan(&mut self, t_ms: u32) {
        self.add_pan(t_ms.saturating_sub(450), t_ms.saturating_add(150));
    }

    fn add_pan(&mut self, start: u32, end: u32) {
        let full = self.pans.len() >= MAX_CLICK_EVENTS;
        if let Some(last) = self.pans.last_mut() {
            if full || start <= last[1] {
                last[1] = last[1].max(end);
                return;
            }
        }
        self.pans.push([start, end]);
    }

    pub(crate) fn stationary_span(&self, t: u32) -> Option<[u32; 2]> {
        let i = self.pans.partition_point(|p| p[1] <= t);
        let end = self.pans.get(i).map_or(u32::MAX, |p| p[0]);
        let start = i.checked_sub(1).map_or(0, |j| self.pans[j][1]);
        (t < end).then_some([start, end])
    }

    /// Push a viewport-relative pointer coordinate at active recording timestamp `t_ms`.
    /// Throttles to ~60 Hz (`>= 16 ms`) except for the first sample or large jumps (`> 24 px`).
    pub fn push_sample(&mut self, t_ms: u32, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() || self.samples.len() >= MAX_POINTER_SAMPLES {
            return false;
        }
        let cx = x.clamp(0.0, self.viewport[0].max(1) as f32);
        let cy = y.clamp(0.0, self.viewport[1].max(1) as f32);
        if let Some(last) = self.samples.last() {
            if t_ms < last.t_ms {
                return false;
            }
            let dt = t_ms - last.t_ms;
            let dist_sq = (cx - last.x) * (cx - last.x) + (cy - last.y) * (cy - last.y);
            if dt < MIN_SAMPLE_INTERVAL_MS && dist_sq < 24.0 * 24.0 {
                return false;
            }
            if dt == 0 && (cx - last.x).abs() < 0.5 && (cy - last.y).abs() < 0.5 {
                return false;
            }
        }
        self.samples.push(PointerSample { t_ms, x: cx, y: cy });
        true
    }

    /// Push a mouse button event at active recording timestamp `t_ms`.
    pub fn push_click(
        &mut self,
        t_ms: u32,
        x: f32,
        y: f32,
        button: RippleButton,
        is_down: bool,
    ) -> bool {
        if !x.is_finite() || !y.is_finite() || self.clicks.len() >= MAX_CLICK_EVENTS {
            return false;
        }
        if self.clicks.last().is_some_and(|c| t_ms < c.t_ms) {
            return false;
        }
        let cx = x.clamp(0.0, self.viewport[0].max(1) as f32);
        let cy = y.clamp(0.0, self.viewport[1].max(1) as f32);
        self.clicks.push(ClickEvent {
            t_ms,
            x: cx,
            y: cy,
            button,
            is_down,
        });
        true
    }

    /// Deterministically remap pointer samples and click events through `TimelinePlan`.
    /// Cut segments drop enclosed events; `2x/4x/8x` segments compress timestamps to output time.
    pub fn remap_for_timeline(&self, plan: &TimelinePlan) -> Self {
        let mut out = Self::new(self.viewport);
        let pieces = plan.piecewise_pieces();
        let mut out_offset = 0u64;
        for piece in pieces {
            let Some(f) = piece.factor else {
                continue;
            };
            let factor = u64::from(f.max(1));
            let piece_out_len = piece.output_eighths();
            for &[start, end] in &self.pans {
                let a = start.max(piece.src_start);
                let b = end.min(piece.src_end);
                if a < b {
                    let map = |t| out_offset + u64::from(t - piece.src_start) * 8 / factor;
                    out.add_pan((map(a) / 8) as u32, map(b).div_ceil(8) as u32);
                }
            }
            // A trim can lie entirely between two captured positions. Interpolate both
            // boundaries, but never fabricate clicks or interpolate across a removed cut.
            let first = self.samples.partition_point(|s| s.t_ms < piece.src_start);
            if self
                .samples
                .get(first)
                .is_none_or(|s| s.t_ms != piece.src_start)
            {
                if let Some((x, y)) = self.sample_raw(piece.src_start) {
                    out.samples.push(PointerSample {
                        t_ms: (out_offset / 8) as u32,
                        x,
                        y,
                    });
                }
            }
            for s in &self.samples {
                if s.t_ms >= piece.src_start && s.t_ms < piece.src_end {
                    let mapped =
                        (out_offset + u64::from(s.t_ms - piece.src_start) * 8 / factor) / 8;
                    let mapped_ms = mapped.min(u64::from(u32::MAX)) as u32;
                    // Already bounded and sampled at capture time. Do not decimate again at 8x.
                    out.samples.push(PointerSample {
                        t_ms: mapped_ms,
                        ..*s
                    });
                }
            }
            let last_ms = ((out_offset + piece_out_len).div_ceil(8) - 1) as u32;
            if out.samples.last().is_some_and(|s| s.t_ms < last_ms) {
                if let Some((x, y)) = self.sample_raw(piece.src_end - 1) {
                    out.samples.push(PointerSample {
                        t_ms: last_ms,
                        x,
                        y,
                    });
                }
            }
            for c in &self.clicks {
                if c.t_ms >= piece.src_start && c.t_ms < piece.src_end {
                    let mapped =
                        (out_offset + u64::from(c.t_ms - piece.src_start) * 8 / factor) / 8;
                    let mapped_ms = mapped.min(u64::from(u32::MAX)) as u32;
                    let _ = out.push_click(mapped_ms, c.x, c.y, c.button, c.is_down);
                }
            }
            out_offset = out_offset.saturating_add(piece_out_len);
        }
        out
    }

    /// Linearly interpolate the raw pointer position at active timestamp `t_ms`.
    pub fn sample_raw(&self, t_ms: u32) -> Option<(f32, f32)> {
        let first = self.samples.first()?;
        if t_ms <= first.t_ms {
            return Some((first.x, first.y));
        }
        let idx = self.samples.partition_point(|s| s.t_ms <= t_ms);
        if idx >= self.samples.len() {
            let last = self.samples.last().unwrap();
            return Some((last.x, last.y));
        }
        let a = self.samples[idx - 1];
        let b = self.samples[idx];
        let span = b.t_ms.saturating_sub(a.t_ms).max(1) as f32;
        let t = ((t_ms.saturating_sub(a.t_ms)) as f32 / span).clamp(0.0, 1.0);
        Some((a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t))
    }
}

/// Project a `ZoomPlan` from source recording time through a `TimelinePlan` (trim/cut/speed).
/// Segments inside Cut spans are removed; straddling segments are split; speed spans compress.
pub fn remap_zoom_plan(zoom: &ZoomPlan, plan: &TimelinePlan) -> ZoomPlan {
    if zoom.is_empty() {
        return ZoomPlan::empty();
    }
    let pieces = plan.piecewise_pieces();
    let mut mapped: Vec<ZoomSegment> = Vec::with_capacity(MAX_ZOOM_SEGMENTS);
    let mut out_offset = 0u64;
    for piece in pieces {
        let Some(f) = piece.factor else {
            continue;
        };
        let factor = u64::from(f.max(1));
        let piece_out_len = piece.output_eighths();
        for seg in zoom.segments() {
            let lo = seg.start_ms.max(piece.src_start);
            let hi = seg.end_ms.min(piece.src_end);
            if hi <= lo {
                continue;
            }
            let out_start = ((out_offset + u64::from(lo - piece.src_start) * 8 / factor) / 8)
                .min(u64::from(u32::MAX)) as u32;
            let out_end = (out_offset + u64::from(hi - piece.src_start) * 8 / factor)
                .div_ceil(8)
                .max(u64::from(out_start) + 1)
                .min(u64::from(u32::MAX)) as u32;
            if let Some(prev) = mapped.last_mut() {
                let same_focus = (prev.scale - seg.scale).abs() < 0.01
                    && (prev.focus_x - seg.focus_x).abs() < 0.005
                    && (prev.focus_y - seg.focus_y).abs() < 0.005;
                if same_focus && prev.end_ms >= out_start {
                    prev.end_ms = prev.end_ms.max(out_end);
                    continue;
                }
            }
            if mapped.len() < MAX_ZOOM_SEGMENTS {
                mapped.push(ZoomSegment {
                    start_ms: out_start,
                    end_ms: out_end,
                    scale: seg.scale,
                    focus_x: seg.focus_x,
                    focus_y: seg.focus_y,
                });
            }
        }
        out_offset = out_offset.saturating_add(piece_out_len);
    }
    ZoomPlan::from_segments(&mapped)
}

#[cfg(test)]
#[path = "record_pointer_log_tests.rs"]
mod tests;
