//! Anti-dizzy click clustering, critically damped spring zoom camera, and exact crop resampling.
use crate::record_pointer_log::PointerLog;

pub const MAX_ZOOM_SEGMENTS: usize = 16;
pub const MIN_ZOOM_HOLD_MS: u32 = 900;
pub const BRIDGE_GAP_MS: u32 = 450;
pub const CLUSTER_DT_MS: u32 = 1_800;
pub const CLUSTER_DIST_RATIO: f32 = 0.28;
pub const PAN_DIST_RATIO: f32 = 0.40;
const ZOOM_PRE_LEAD_MS: u32 = 150;
const ZOOM_POST_HOLD_MS: u32 = 1_050;
const CAMERA_OMEGA: f32 = 10.0;
const MAX_STEP_SEC: f32 = 0.050;
const SETTLE_POS_EPS: f32 = 0.0005;
const SETTLE_VEL_EPS: f32 = 0.002;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomSegment {
    pub start_ms: u32,
    pub end_ms: u32,
    pub scale: f32,
    pub focus_x: f32,
    pub focus_y: f32,
}

impl ZoomSegment {
    pub const ZERO: Self = Self {
        start_ms: 0,
        end_ms: 0,
        scale: 1.8,
        focus_x: 0.5,
        focus_y: 0.5,
    };

    pub fn sanitized(mut self) -> Self {
        self.scale = self.scale.clamp(1.2, 3.0);
        self.focus_x = self.focus_x.clamp(0.0, 1.0);
        self.focus_y = self.focus_y.clamp(0.0, 1.0);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomPlan {
    segments: [ZoomSegment; MAX_ZOOM_SEGMENTS],
    len: u8,
}

impl Default for ZoomPlan {
    fn default() -> Self {
        Self::empty()
    }
}

impl ZoomPlan {
    pub const fn empty() -> Self {
        Self {
            segments: [ZoomSegment::ZERO; MAX_ZOOM_SEGMENTS],
            len: 0,
        }
    }

    pub fn from_segments(input: &[ZoomSegment]) -> Self {
        let mut plan = Self::empty();
        let mut list: Vec<ZoomSegment> = input
            .iter()
            .copied()
            .filter(|s| s.end_ms > s.start_ms)
            .map(ZoomSegment::sanitized)
            .collect();
        list.sort_by_key(|s| (s.start_ms, s.end_ms));
        for seg in list.into_iter().take(MAX_ZOOM_SEGMENTS) {
            plan.segments[plan.len as usize] = seg;
            plan.len += 1;
        }
        plan
    }

    pub fn segments(&self) -> &[ZoomSegment] {
        &self.segments[..self.len as usize]
    }

    pub fn len(&self) -> usize {
        self.len as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn hit(&self, t_ms: u32) -> Option<usize> {
        self.segments()
            .iter()
            .position(|s| t_ms >= s.start_ms && t_ms < s.end_ms)
    }

    pub fn insert(&mut self, seg: ZoomSegment) -> Option<usize> {
        if seg.end_ms <= seg.start_ms || self.len as usize >= MAX_ZOOM_SEGMENTS {
            return None;
        }
        let mut items = self.segments().to_vec();
        items.push(seg.sanitized());
        items.sort_by_key(|s| (s.start_ms, s.end_ms));
        // Resolve overlaps softly by truncating previous segment end to next start.
        for i in 1..items.len() {
            if items[i - 1].end_ms > items[i].start_ms {
                items[i - 1].end_ms = items[i].start_ms;
            }
        }
        items.retain(|s| s.end_ms > s.start_ms);
        *self = Self::from_segments(&items);
        self.segments()
            .iter()
            .position(|s| s.start_ms == seg.start_ms)
            .or_else(|| self.len().checked_sub(1))
    }

    pub fn remove(&mut self, index: usize) -> bool {
        if index >= self.len() {
            return false;
        }
        let mut items = self.segments().to_vec();
        items.remove(index);
        *self = Self::from_segments(&items);
        true
    }

    pub fn resize(&mut self, index: usize, start_ms: u32, end_ms: u32) -> Option<usize> {
        if index >= self.len() {
            return None;
        }
        let min_end = start_ms.saturating_add(200);
        let lo = if index > 0 {
            start_ms.max(self.segments[index - 1].end_ms)
        } else {
            start_ms
        };
        let hi = if index + 1 < self.len() {
            end_ms.max(min_end).min(self.segments[index + 1].start_ms)
        } else {
            end_ms.max(min_end)
        };
        if hi <= lo {
            return None;
        }
        self.segments[index].start_ms = lo;
        self.segments[index].end_ms = hi;
        Some(index)
    }

    pub fn set_scale(&mut self, index: usize, scale: f32) -> bool {
        if index >= self.len() {
            return false;
        }
        self.segments[index].scale = scale.clamp(1.2, 3.0);
        true
    }

    pub fn set_focus(&mut self, index: usize, focus_x: f32, focus_y: f32) -> bool {
        if index >= self.len() {
            return false;
        }
        self.segments[index].focus_x = focus_x.clamp(0.0, 1.0);
        self.segments[index].focus_y = focus_y.clamp(0.0, 1.0);
        true
    }

    /// Anti-dizzy click clustering:
    /// - Merges consecutive clicks with `dt <= 1800ms` and dist `<= 28%` of short side.
    /// - Cross-screen jumps (`> 40%` of viewport) within `1800ms` chain back-to-back segments
    ///   so the spring camera pans smoothly instead of bouncing out to `1.0x`.
    /// - Enforces min hold `900ms`, bridges gaps `< 450ms`, and caps at `MAX_ZOOM_SEGMENTS`.
    pub fn auto_cluster(log: &PointerLog, duration_ms: u32, default_scale: f32) -> Self {
        Self::cluster_clicks(log, duration_ms, default_scale, true)
    }

    pub fn cluster_clicks(
        log: &PointerLog,
        duration_ms: u32,
        default_scale: f32,
        include_right: bool,
    ) -> Self {
        Self::cluster_filtered(log, duration_ms, default_scale, |right| {
            include_right || !right
        })
    }

    pub fn cluster_right_clicks(log: &PointerLog, duration_ms: u32, default_scale: f32) -> Self {
        Self::cluster_filtered(log, duration_ms, default_scale, |right| right)
    }

    fn cluster_filtered(
        log: &PointerLog,
        duration_ms: u32,
        default_scale: f32,
        accept: impl Fn(bool) -> bool,
    ) -> Self {
        let vw = log.viewport[0].max(1) as f32;
        let vh = log.viewport[1].max(1) as f32;
        let short_side = vw.min(vh);
        let scale = default_scale.clamp(1.2, 3.0);
        let downs = log
            .clicks()
            .iter()
            .filter(|c| c.is_down && c.t_ms <= duration_ms)
            .filter(|c| accept(c.button == crate::record_burnin_model::RippleButton::Right));
        if duration_ms == 0 {
            return Self::empty();
        }
        let mut raw: Vec<(u32, u32, f32, f32, u32)> = Vec::new();
        for c in downs {
            // The recording already pans under a moving viewport. Do not layer a
            // second camera move over it, or cluster across unrelated viewports.
            let Some([stable_from, _]) = log.stationary_span(c.t_ms) else {
                continue;
            };
            let fx = (c.x / vw).clamp(0.0, 1.0);
            let fy = (c.y / vh).clamp(0.0, 1.0);
            let c_start = c.t_ms.saturating_sub(ZOOM_PRE_LEAD_MS);
            let c_end = c.t_ms.saturating_add(ZOOM_POST_HOLD_MS).min(duration_ms);
            if let Some(last) = raw.last_mut().filter(|last| last.4 >= stable_from) {
                let dt = c.t_ms.saturating_sub(last.4);
                let dx = (c.x - last.2 * vw).abs();
                let dy = (c.y - last.3 * vh).abs();
                let dist = (dx * dx + dy * dy).sqrt();
                let dist_ratio = dist / short_side;
                if dt <= CLUSTER_DT_MS && dist_ratio <= CLUSTER_DIST_RATIO {
                    last.1 = last.1.max(c_end);
                    last.2 = (last.2 + fx) * 0.5;
                    last.3 = (last.3 + fy) * 0.5;
                    last.4 = c.t_ms;
                    continue;
                }
                if dt <= CLUSTER_DT_MS && dist_ratio > PAN_DIST_RATIO {
                    // Chain back-to-back so the spring smoothly pans instead of zooming out to 1x.
                    let split = c_start.max(last.0.saturating_add(200)).min(duration_ms);
                    last.1 = split;
                    let pan_end = c_end
                        .max(split.saturating_add(MIN_ZOOM_HOLD_MS))
                        .min(duration_ms);
                    raw.push((split, pan_end, fx, fy, c.t_ms));
                    continue;
                }
            }
            raw.push((c_start, c_end, fx, fy, c.t_ms));
        }
        // Bridge narrow gaps (< 450 ms) and enforce minimum hold (900 ms).
        let mut out: Vec<ZoomSegment> = Vec::with_capacity(raw.len());
        for (mut start, mut end, fx, fy, click) in raw {
            if end.saturating_sub(start) < MIN_ZOOM_HOLD_MS {
                end = start.saturating_add(MIN_ZOOM_HOLD_MS).min(duration_ms);
                if end.saturating_sub(start) < MIN_ZOOM_HOLD_MS {
                    start = end.saturating_sub(MIN_ZOOM_HOLD_MS);
                }
            }
            let Some([lo, hi]) = log.stationary_span(click) else {
                continue;
            };
            start = start.max(lo);
            end = end.min(hi);
            if hi != u32::MAX && end.saturating_sub(start) < MIN_ZOOM_HOLD_MS {
                continue;
            }
            if let Some(prev) = out.last_mut().filter(|prev| prev.end_ms >= lo) {
                if start < prev.end_ms {
                    start = prev.end_ms;
                } else if start - prev.end_ms < BRIDGE_GAP_MS {
                    prev.end_ms = start;
                }
            }
            if end > start {
                out.push(ZoomSegment {
                    start_ms: start,
                    end_ms: end,
                    scale,
                    focus_x: fx,
                    focus_y: fy,
                });
            }
        }
        Self::from_segments(&out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CropRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraSample {
    pub zoom: f32,
    pub crop: CropRect,
}

#[derive(Clone, Debug)]
pub struct AutoZoomCamera {
    zoom: f32,
    v_zoom: f32,
    cx: f32,
    cy: f32,
    vx: f32,
    vy: f32,
    t_ms: u32,
}

impl Default for AutoZoomCamera {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoZoomCamera {
    pub fn new() -> Self {
        Self {
            zoom: 1.0,
            v_zoom: 0.0,
            cx: 0.5,
            cy: 0.5,
            vx: 0.0,
            vy: 0.0,
            t_ms: 0,
        }
    }

    pub fn step_to(
        &mut self,
        plan: &ZoomPlan,
        frame_size: [u32; 2],
        target_ms: u32,
    ) -> CameraSample {
        if target_ms < self.t_ms {
            *self = Self::new();
        }
        while self.t_ms < target_ms {
            let step = (target_ms - self.t_ms).min(16);
            self.t_ms += step;
            let (tz, tx, ty) = match plan.hit(self.t_ms) {
                Some(idx) => {
                    let s = plan.segments[idx];
                    (s.scale, s.focus_x, s.focus_y)
                }
                None => (1.0, 0.5, 0.5),
            };
            let dt = (step as f32 / 1000.0).clamp(0.0, MAX_STEP_SEC);
            (self.zoom, self.v_zoom) = step_spring(self.zoom, self.v_zoom, tz, dt);
            (self.cx, self.vx) = step_spring(self.cx, self.vx, tx, dt);
            (self.cy, self.vy) = step_spring(self.cy, self.vy, ty, dt);
        }
        let z = self.zoom.clamp(1.0, 3.0);
        let crop = clamped_crop(frame_size, z, self.cx, self.cy);
        CameraSample { zoom: z, crop }
    }

    pub fn sample_at(plan: &ZoomPlan, frame_size: [u32; 2], t_ms: u32) -> CameraSample {
        if plan.is_empty() {
            return CameraSample {
                zoom: 1.0,
                crop: clamped_crop(frame_size, 1.0, 0.5, 0.5),
            };
        }
        let mut cam = Self::new();
        cam.step_to(plan, frame_size, t_ms)
    }
}

#[inline]
fn step_spring(pos: f32, vel: f32, target: f32, dt: f32) -> (f32, f32) {
    let delta = target - pos;
    if delta == 0.0 && vel == 0.0 {
        return (pos, 0.0);
    }
    let vel = if delta * vel < 0.0 { 0.0 } else { vel };
    if delta.abs() < SETTLE_POS_EPS && vel.abs() < SETTLE_VEL_EPS {
        return (target, 0.0);
    }
    let exp = (-CAMERA_OMEGA * dt).exp();
    let d = pos - target;
    let tmp = (vel + CAMERA_OMEGA * d) * dt;
    let mut next_pos = target + (d + tmp) * exp;
    let mut next_vel = (vel - CAMERA_OMEGA * tmp) * exp;
    if (target - next_pos) * delta <= 0.0
        || ((next_pos - target).abs() < SETTLE_POS_EPS && next_vel.abs() < SETTLE_VEL_EPS)
    {
        next_pos = target;
        next_vel = 0.0;
    }
    (next_pos, next_vel)
}

/// Compute a crop rectangle strictly clamped inside `[0..frame_w, 0..frame_h]`.
pub fn clamped_crop(frame_size: [u32; 2], zoom: f32, focus_x: f32, focus_y: f32) -> CropRect {
    let fw = frame_size[0].max(1) as f32;
    let fh = frame_size[1].max(1) as f32;
    let z = zoom.clamp(1.0, 3.0);
    let w = (fw / z).clamp(1.0, fw);
    let h = (fh / z).clamp(1.0, fh);
    let x = (focus_x.clamp(0.0, 1.0) * fw - w * 0.5).clamp(0.0, (fw - w).max(0.0));
    let y = (focus_y.clamp(0.0, 1.0) * fh - h * 0.5).clamp(0.0, (fh - h).max(0.0));
    CropRect { x, y, w, h }
}

/// Exact inverse mapping: normalized preview click `uv in [0..1]^2` -> source focus `[0..1]^2`.
pub fn preview_point_to_source_focus(
    preview_uv: (f32, f32),
    crop: CropRect,
    frame_size: [u32; 2],
) -> (f32, f32) {
    let fw = frame_size[0].max(1) as f32;
    let fh = frame_size[1].max(1) as f32;
    let u = preview_uv.0.clamp(0.0, 1.0);
    let v = preview_uv.1.clamp(0.0, 1.0);
    let sx = (crop.x + u * crop.w) / fw;
    let sy = (crop.y + v * crop.h) / fh;
    (sx.clamp(0.0, 1.0), sy.clamp(0.0, 1.0))
}

/// Bilinear crop + resample into opaque BGRA (`alpha == 255`), strictly bounds-clamped.
pub fn crop_and_resample_bgra(
    src: &[u8],
    src_size: [u32; 2],
    crop: CropRect,
    dst: &mut [u8],
    dst_size: [u32; 2],
) {
    let (sw, sh) = (src_size[0] as usize, src_size[1] as usize);
    let (dw, dh) = (dst_size[0] as usize, dst_size[1] as usize);
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return;
    }
    if src.len() != sw * sh * 4 || dst.len() != dw * dh * 4 {
        return;
    }
    let max_x = (sw - 1) as f32;
    let max_y = (sh - 1) as f32;
    for dy in 0..dh {
        let v = (dy as f32 + 0.5) / dh as f32;
        let sy = (crop.y + v * crop.h - 0.5).clamp(0.0, max_y);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        let row0 = y0 * sw * 4;
        let row1 = y1 * sw * 4;
        let out_row = &mut dst[dy * dw * 4..(dy + 1) * dw * 4];
        for dx in 0..dw {
            let u = (dx as f32 + 0.5) / dw as f32;
            let sx = (crop.x + u * crop.w - 0.5).clamp(0.0, max_x);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;
            let i00 = row0 + x0 * 4;
            let i10 = row0 + x1 * 4;
            let i01 = row1 + x0 * 4;
            let i11 = row1 + x1 * 4;
            let di = dx * 4;
            for c in 0..3 {
                let top = src[i00 + c] as f32 + (src[i10 + c] as f32 - src[i00 + c] as f32) * fx;
                let bot = src[i01 + c] as f32 + (src[i11 + c] as f32 - src[i01 + c] as f32) * fx;
                out_row[di + c] = (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u8;
            }
            out_row[di + 3] = 255;
        }
    }
}

#[cfg(test)]
#[path = "record_auto_zoom_tests.rs"]
mod tests;
