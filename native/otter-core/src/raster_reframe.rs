//! Unified canvas reframe (`[left, top, right, bottom]` with negative/out-of-bounds expansion),
//! four-edge independent mode-bucket background color sampling, and zero-full-res scaled preview.
use crate::{
    pixels::{self, Pixels},
    raster_strip::{self, Axis, StripError, MAX_STRIP_EDGE},
    raster_strip_sample::{sample_edge_color_in_view, StripView},
    viewport::checked_image_bytes,
};

/// Target integer box in visible-frame coordinates `[0..W_vis, 0..H_vis]`; negative or `> W/H` expands outward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl IntRect {
    pub const fn full(size: (u32, u32)) -> Self {
        Self {
            left: 0,
            top: 0,
            right: size.0 as i32,
            bottom: size.1 as i32,
        }
    }

    pub fn dimensions(self) -> Option<(u32, u32)> {
        let w = i64::from(self.right) - i64::from(self.left);
        let h = i64::from(self.bottom) - i64::from(self.top);
        (w > 0 && h > 0 && w <= i64::from(u32::MAX) && h <= i64::from(u32::MAX))
            .then_some((w as u32, h as u32))
    }

    pub fn is_full(self, size: (u32, u32)) -> bool {
        self == Self::full(size)
    }

    pub fn is_pure_inward(self, size: (u32, u32)) -> bool {
        self.left >= 0
            && self.top >= 0
            && self.right > self.left
            && self.bottom > self.top
            && (self.right as u32) <= size.0
            && (self.bottom as u32) <= size.1
    }

    pub fn has_outward_expansion(self, size: (u32, u32)) -> bool {
        self.dimensions().is_some()
            && (self.left < 0
                || self.top < 0
                || self.right > size.0 as i32
                || self.bottom > size.1 as i32)
    }
}

/// Premultiplied BGRA fill colors for each outward-expanded edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EdgeColors {
    pub left: [u8; 4],
    pub top: [u8; 4],
    pub right: [u8; 4],
    pub bottom: [u8; 4],
}

impl EdgeColors {
    pub const fn uniform(color: [u8; 4]) -> Self {
        Self {
            left: color,
            top: color,
            right: color,
            bottom: color,
        }
    }

    /// Sample only edges that actually expand outward using each edge's outermost 2 px scanlines.
    pub fn sample_in_view(pixels: &[u8], size: (u32, u32), view: StripView, rect: IntRect) -> Self {
        let (vw, vh) = view.size;
        let edge = |cond: bool, axis: Axis, split: u32| {
            if cond {
                sample_edge_color_in_view(pixels, size, view, axis, split)
            } else {
                [0; 4]
            }
        };
        Self {
            left: edge(rect.left < 0 && vw > 0, Axis::Vertical, u32::from(vw > 1)),
            right: edge(
                rect.right > vw as i32 && vw > 0,
                Axis::Vertical,
                vw.saturating_sub(1),
            ),
            top: edge(rect.top < 0 && vh > 0, Axis::Horizontal, u32::from(vh > 1)),
            bottom: edge(
                rect.bottom > vh as i32 && vh > 0,
                Axis::Horizontal,
                vh.saturating_sub(1),
            ),
        }
    }

    pub fn sample_direct(pixels: &[u8], size: (u32, u32), rect: IntRect) -> Self {
        let full = crate::crop_geometry::Rect {
            x: 0.0,
            y: 0.0,
            width: size.0 as f64,
            height: size.1 as f64,
        };
        StripView::new(full, size, None).map_or(Self::uniform([0; 4]), |view| {
            Self::sample_in_view(pixels, size, view, rect)
        })
    }
}

/// Synthesize `(out_w, out_h)` pixels: top/bottom bands span `[0, out_w)`, left/right bands span
/// middle rows `[max(0, -T), out_h - max(0, B - H))`, and visible intersection copies without loss.
pub fn reframe(
    source: &Pixels,
    size: (u32, u32),
    rect: IntRect,
    colors: EdgeColors,
    cancelled: impl Fn() -> bool,
) -> Result<((u32, u32), Pixels), StripError> {
    let src_bytes = checked_image_bytes(size.0, size.1).ok_or(StripError::InvalidInput)?;
    if source.len() != src_bytes
        || size.0 == 0
        || size.1 == 0
        || ![colors.left, colors.top, colors.right, colors.bottom]
            .into_iter()
            .all(|c| c[0] <= c[3] && c[1] <= c[3] && c[2] <= c[3])
    {
        return Err(StripError::InvalidInput);
    }
    let (out_w, out_h) = rect.dimensions().ok_or(StripError::TooSmall)?;
    if out_w < 4 || out_h < 4 {
        return Err(StripError::TooSmall);
    }
    if out_w > MAX_STRIP_EDGE || out_h > MAX_STRIP_EDGE {
        return Err(StripError::DimensionLimit);
    }
    if cancelled() {
        return Err(StripError::Cancelled);
    }
    let (mut out, lease) = raster_strip::allocate_buffer((out_w, out_h), pixels::reserve)?;
    out.resize(out.capacity(), 0);

    let (sw, sh, ow_i) = (i64::from(size.0), i64::from(size.1), i64::from(out_w));
    let (l64, r64, t64) = (
        i64::from(rect.left),
        i64::from(rect.right),
        i64::from(rect.top),
    );
    let (ow, oh) = (out_w as usize, out_h as usize);
    let (src_stride, dst_stride) = (size.0 as usize * 4, ow * 4);
    let left_pad = (-l64).clamp(0, ow_i) as usize;
    let right_start = (sw - l64).clamp(0, ow_i) as usize;
    let copy_sx0 = l64.clamp(0, sw) as usize;
    let copy_sx1 = r64.clamp(0, sw) as usize;
    let copy_len = copy_sx1.saturating_sub(copy_sx0) * 4;

    for dy in 0..oh {
        if dy & 31 == 0 && cancelled() {
            return Err(StripError::Cancelled);
        }
        let row = &mut out[dy * dst_stride..(dy + 1) * dst_stride];
        let sy = t64 + dy as i64;
        if sy < 0 {
            fill_px(row, colors.top);
        } else if sy >= sh {
            fill_px(row, colors.bottom);
        } else {
            fill_px(&mut row[..left_pad * 4], colors.left);
            if copy_len > 0 {
                let s_off = sy as usize * src_stride + copy_sx0 * 4;
                let d_off = left_pad * 4;
                row[d_off..d_off + copy_len].copy_from_slice(&source[s_off..s_off + copy_len]);
            }
            fill_px(&mut row[right_start * 4..], colors.right);
        }
    }
    if cancelled() {
        return Err(StripError::Cancelled);
    }
    Ok(((out_w, out_h), Pixels::from_reserved(out, lease)))
}

#[inline]
fn fill_px(slice: &mut [u8], color: [u8; 4]) {
    if color == [0, 0, 0, 0] {
        slice.fill(0);
    } else {
        for px in slice.chunks_exact_mut(4) {
            px.copy_from_slice(&color);
        }
    }
}

pub(crate) fn render_reframe_preview_into(
    base: (&[u8], (u32, u32)),
    annotations: Option<(&[u8], (u32, u32))>,
    vis: StripView,
    (rect, colors): (IntRect, EdgeColors),
    dst: &mut [u8],
    (dst_stride, dst_size): (usize, (u32, u32)),
) {
    let (dw, dh) = dst_size;
    let (Some((res_w, res_h)), Some(row_bytes)) = (
        rect.dimensions(),
        raster_strip::tap::valid_strided_row(dst.len(), dst_stride, dst_size),
    ) else {
        return;
    };
    let scale = |v: u32, num: u32, den: u32| -> i64 {
        ((u64::from(v) * u64::from(num)) / u64::from(den.max(1)))
            .min(u64::from(num.saturating_sub(1))) as i64
    };
    let rx_lut: Vec<i64> = (0..dw)
        .map(|dx| i64::from(rect.left) + scale(dx, res_w, dw))
        .collect();
    let vx_lut: Vec<Option<u32>> = rx_lut
        .iter()
        .map(|&rx| (rx >= 0 && rx < i64::from(vis.size.0)).then_some(rx as u32))
        .collect();
    let base_plan = raster_strip::tap::LayerPlan::base(base.0, base.1, vis, &vx_lut);
    let ann_plan =
        annotations.map(|(p, sz)| raster_strip::tap::LayerPlan::annotations(p, sz, vis, &vx_lut));

    for dy in 0..dh {
        let r0 = dy as usize * dst_stride;
        let row = &mut dst[r0..r0 + row_bytes];
        let ry = i64::from(rect.top) + scale(dy, res_h, dh);
        if ry < 0 || ry >= i64::from(vis.size.1) {
            let fill = if ry < 0 { colors.top } else { colors.bottom };
            raster_strip::fill_insert_row(row, dy, fill);
            continue;
        }
        let vy = ry as u32;
        let (base_y, ann_y) = (
            base_plan.y_tap(vy),
            ann_plan.as_ref().and_then(|p| p.y_tap(vy)),
        );
        for dx in 0..dw {
            let idx = dx as usize;
            let mut px = if rx_lut[idx] < 0 {
                colors.left
            } else if rx_lut[idx] >= i64::from(vis.size.0) {
                colors.right
            } else {
                raster_strip::tap::sample_composed(
                    &base_plan,
                    base_y,
                    ann_plan.as_ref(),
                    ann_y,
                    idx,
                )
            };
            if px[3] < 255 {
                raster_strip::tap::composite_checker(&mut px, dx, dy);
            }
            row[idx * 4..idx * 4 + 4].copy_from_slice(&px);
        }
    }
    raster_strip::draw_outer_border(dst, dst_stride, dw as usize, dh as usize);
}

#[cfg(test)]
#[path = "raster_reframe_tests.rs"]
mod tests;
