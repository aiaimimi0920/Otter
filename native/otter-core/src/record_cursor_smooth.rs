//! 1-Euro pointer trajectory smoothing, click-press scale bounce, and antialiased SDF vector arrow cursor.
use crate::record_auto_zoom::CropRect;
use crate::record_pointer_log::PointerLog;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorFrame {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub visible: bool,
}

/// 1-Euro low-pass filter state for jitter-free yet responsive pointer motion.
#[derive(Clone, Copy, Debug)]
struct OneEuro {
    x: f32,
    dx: f32,
    min_cutoff: f32,
    beta: f32,
    d_cutoff: f32,
    initialized: bool,
}

impl OneEuro {
    fn new(min_cutoff: f32, beta: f32, d_cutoff: f32) -> Self {
        Self {
            x: 0.0,
            dx: 0.0,
            min_cutoff,
            beta,
            d_cutoff,
            initialized: false,
        }
    }

    fn alpha(cutoff: f32, dt: f32) -> f32 {
        let tau = 1.0 / (2.0 * std::f32::consts::PI * cutoff.max(0.05));
        1.0 / (1.0 + tau / dt.max(0.001))
    }

    fn step(&mut self, value: f32, dt_sec: f32) -> f32 {
        if !self.initialized {
            self.x = value;
            self.dx = 0.0;
            self.initialized = true;
            return value;
        }
        let dt = dt_sec.clamp(0.001, 0.1);
        let raw_dx = (value - self.x) / dt;
        let a_d = Self::alpha(self.d_cutoff, dt);
        self.dx += a_d * (raw_dx - self.dx);
        let cutoff = self.min_cutoff + self.beta * self.dx.abs();
        let a = Self::alpha(cutoff, dt);
        self.x += a * (value - self.x);
        self.x
    }
}

#[derive(Clone, Debug)]
pub struct SmoothCursorSolver {
    fx: OneEuro,
    fy: OneEuro,
    last_t_ms: u32,
    initialized: bool,
}

impl Default for SmoothCursorSolver {
    fn default() -> Self {
        Self::new()
    }
}

impl SmoothCursorSolver {
    pub fn new() -> Self {
        Self {
            fx: OneEuro::new(1.5, 0.02, 1.0),
            fy: OneEuro::new(1.5, 0.02, 1.0),
            last_t_ms: 0,
            initialized: false,
        }
    }

    /// Evaluate smoothed cursor position (mapped through `crop` into `[0..dst_w, 0..dst_h]`)
    /// and click-press scale bounce at active timestamp `t_ms`.
    pub fn sample(
        &mut self,
        log: &PointerLog,
        t_ms: u32,
        crop: CropRect,
        dst_size: [u32; 2],
    ) -> CursorFrame {
        if log.samples().is_empty() {
            return CursorFrame {
                x: 0.0,
                y: 0.0,
                scale: 1.0,
                visible: false,
            };
        }
        if !self.initialized || t_ms < self.last_t_ms {
            *self = Self::new();
            self.initialized = true;
        }
        while self.last_t_ms < t_ms {
            let step = (t_ms - self.last_t_ms).min(16);
            self.last_t_ms += step;
            if let Some((rx, ry)) = log.sample_raw(self.last_t_ms) {
                let dt = step as f32 / 1000.0;
                self.fx.step(rx, dt);
                self.fy.step(ry, dt);
            }
        }
        if !self.fx.initialized {
            if let Some((rx, ry)) = log.sample_raw(t_ms) {
                self.fx.step(rx, 0.016);
                self.fy.step(ry, 0.016);
            }
        }
        project_cursor(
            (self.fx.x, self.fy.x),
            click_bounce_scale(log, t_ms),
            crop,
            dst_size,
        )
    }
}

/// WGC still hid the pointer when smoothing is switched off in the export dialog.
pub fn raw_cursor(log: &PointerLog, t_ms: u32, crop: CropRect, dst_size: [u32; 2]) -> CursorFrame {
    log.sample_raw(t_ms).map_or(
        CursorFrame {
            x: 0.,
            y: 0.,
            scale: 1.,
            visible: false,
        },
        |point| project_cursor(point, 1., crop, dst_size),
    )
}

fn project_cursor(
    (x, y): (f32, f32),
    scale: f32,
    crop: CropRect,
    dst_size: [u32; 2],
) -> CursorFrame {
    let dw = dst_size[0].max(1) as f32;
    let dh = dst_size[1].max(1) as f32;
    let ox = ((x - crop.x) / crop.w.max(1.0) * dw).clamp(0.0, dw - 1.0);
    let oy = ((y - crop.y) / crop.h.max(1.0) * dh).clamp(0.0, dh - 1.0);
    let inside = x >= crop.x - 4.0
        && x <= crop.x + crop.w + 4.0
        && y >= crop.y - 4.0
        && y <= crop.y + crop.h + 4.0;
    CursorFrame {
        x: ox,
        y: oy,
        scale,
        visible: inside,
    }
}

/// Click-press scale bounce: dips smoothly to `0.84` on press and springs back to `1.0` over `160 ms`.
pub fn click_bounce_scale(log: &PointerLog, t_ms: u32) -> f32 {
    let mut best = 1.0f32;
    for c in log.clicks().iter().rev() {
        if !c.is_down || c.t_ms > t_ms {
            continue;
        }
        let age = t_ms - c.t_ms;
        if age >= 160 {
            break;
        }
        let p = age as f32 / 160.0;
        let s = if p < 0.25 {
            1.0 - 0.16 * (p / 0.25)
        } else {
            0.84 + 0.16 * ((p - 0.25) / 0.75)
        };
        best = best.min(s);
        break;
    }
    best
}

// Crisp macOS/Windows-inspired vector arrow polygon in local cursor units (hotspot at 0,0).
const ARROW_POLY: [(f32, f32); 7] = [
    (0.0, 0.0),
    (0.0, 17.0),
    (4.2, 13.0),
    (7.3, 19.6),
    (9.9, 18.3),
    (6.9, 11.8),
    (12.2, 11.8),
];

fn point_in_poly(px: f32, py: f32, poly: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let cross = ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / (yj - yi) + xi);
        if cross {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn seg_dist(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-6 {
        return ((px - a.0) * (px - a.0) + (py - a.1) * (py - a.1)).sqrt();
    }
    let t = (((px - a.0) * dx + (py - a.1) * dy) / len_sq).clamp(0.0, 1.0);
    let cx = a.0 + t * dx;
    let cy = a.1 + t * dy;
    ((px - cx) * (px - cx) + (py - cy) * (py - cy)).sqrt()
}

fn poly_sdf(px: f32, py: f32, poly: &[(f32, f32)]) -> f32 {
    let mut min_d = f32::MAX;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        min_d = min_d.min(seg_dist(px, py, poly[j], poly[i]));
        j = i;
    }
    if point_in_poly(px, py, poly) {
        -min_d
    } else {
        min_d
    }
}

#[inline]
fn blend(dst: &mut [u8], rgb: [u8; 3], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    dst[0] = (dst[0] as f32 * inv + rgb[2] as f32 * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[1] = (dst[1] as f32 * inv + rgb[1] as f32 * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[2] = (dst[2] as f32 * inv + rgb[0] as f32 * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[3] = 255;
}

/// Rasterize an antialiased DPI-clean vector arrow cursor onto an opaque BGRA buffer.
pub fn composite_smooth_cursor(bgra: &mut [u8], w: u32, h: u32, dpi_scale: f32, cur: CursorFrame) {
    if !cur.visible || w == 0 || h == 0 || bgra.len() != (w as usize) * (h as usize) * 4 {
        return;
    }
    let s = (dpi_scale.clamp(0.5, 4.0) * cur.scale.clamp(0.6, 1.4)).max(0.5);
    let x0 = (cur.x - 4.0 * s).floor().max(0.0) as u32;
    let y0 = (cur.y - 4.0 * s).floor().max(0.0) as u32;
    let x1 = (cur.x + 18.0 * s).ceil().min(w as f32) as u32;
    let y1 = (cur.y + 24.0 * s).ceil().min(h as f32) as u32;
    let outline = 1.25 / s;
    let feather = 0.85 / s;
    for y in y0..y1 {
        let row_base = y as usize * w as usize * 4;
        for x in x0..x1 {
            let lx = (x as f32 + 0.5 - cur.x) / s;
            let ly = (y as f32 + 0.5 - cur.y) / s;
            let off = row_base + x as usize * 4;
            // Subtle drop shadow offset down-right.
            let sd = poly_sdf(lx - 1.1, ly - 1.6, &ARROW_POLY);
            if sd < 2.2 {
                let sa = ((1.0 - (sd + 0.2) / 2.4).clamp(0.0, 1.0)).powi(2) * 0.35;
                blend(&mut bgra[off..off + 4], [9, 12, 17], sa);
            }
            let d = poly_sdf(lx, ly, &ARROW_POLY);
            if d < outline + feather {
                let edge_cov = ((outline + feather * 0.5 - d) / feather).clamp(0.0, 1.0);
                blend(&mut bgra[off..off + 4], [9, 12, 17], edge_cov);
            }
            if d < feather {
                let fill_cov = ((feather * 0.5 - d) / feather).clamp(0.0, 1.0);
                blend(&mut bgra[off..off + 4], [255, 255, 255], fill_cov);
            }
        }
    }
}

#[cfg(test)]
#[path = "record_cursor_smooth_tests.rs"]
mod tests;
