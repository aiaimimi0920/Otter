//! Scaled two-slice / three-slice preview renderer and seam-hint blending for Rect, StripCut, and StripInsert.
//! Writes directly into caller's small preview buffer with zero full-resolution intermediate allocations.
use super::{Axis, SubRect};
use crate::{
    raster_reframe::{render_reframe_preview_into, EdgeColors, IntRect},
    raster_strip_sample::StripView,
};

#[path = "raster_strip_tap.rs"]
pub(crate) mod tap;
use tap::{composite_checker, sample_composed, valid_strided_row, LayerPlan};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewOp {
    Rect(SubRect),
    Reframe {
        rect: IntRect,
        colors: EdgeColors,
    },
    Cut {
        axis: Axis,
        start: u32,
        end: u32,
        seam_hint: bool,
    },
    Insert {
        axis: Axis,
        split: u32,
        delta: u32,
        fill: [u8; 4],
    },
}

/// Render scaled live preview directly into caller's tightly packed `dst` buffer (`stride == dw * 4`).
pub fn render_preview_into(
    base: (&[u8], (u32, u32)),
    ann: Option<(&[u8], (u32, u32))>,
    vis: StripView,
    op: PreviewOp,
    dst: &mut [u8],
    sz: (u32, u32),
) {
    let stride = sz.0 as usize * 4;
    if dst.len() == stride.saturating_mul(sz.1 as usize) {
        render_preview_strided(base, ann, vis, op, dst, stride, sz);
    }
}

/// Render scaled live preview directly into a strided surface (such as an oversized DIBSection) without scratch copies.
pub fn render_preview_strided(
    base: (&[u8], (u32, u32)),
    ann: Option<(&[u8], (u32, u32))>,
    vis: StripView,
    op: PreviewOp,
    dst: &mut [u8],
    dst_stride: usize,
    sz: (u32, u32),
) {
    let (dw, dh) = sz;
    let Some(row_bytes) = valid_strided_row(dst.len(), dst_stride, sz) else {
        return;
    };
    if let PreviewOp::Reframe { rect, colors } = op {
        return render_reframe_preview_into(base, ann, vis, (rect, colors), dst, (dst_stride, sz));
    }
    let (res_w, res_h) = result_dims(vis, op);
    let vx_lut: Vec<Option<u32>> = (0..dw)
        .map(|dx| map_axis(op, Axis::Vertical, scale_coord(dx, res_w, dw)))
        .collect();
    let base_plan = LayerPlan::base(base.0, base.1, vis, &vx_lut);
    let ann_plan = ann.map(|(p, s)| LayerPlan::annotations(p, s, vis, &vx_lut));
    let fill_px = match op {
        PreviewOp::Insert { fill, .. } => fill,
        _ => [0; 4],
    };
    let seam_dst = seam_position(op, (res_w, res_h), (dw, dh));

    for dy in 0..dh {
        let r0 = dy as usize * dst_stride;
        let row = &mut dst[r0..r0 + row_bytes];
        let Some(vy) = map_axis(op, Axis::Horizontal, scale_coord(dy, res_h, dh)) else {
            fill_insert_row(row, dy, fill_px);
            continue;
        };
        let (base_y, ann_y) = (
            base_plan.y_tap(vy),
            ann_plan.as_ref().and_then(|p| p.y_tap(vy)),
        );
        let h_seam = matches!(seam_dst, Some((Axis::Horizontal, pos)) if pos == dy);
        let v_seam = matches!(seam_dst, Some((Axis::Vertical, _))).then(|| seam_dst.unwrap().1);
        for dx in 0..dw {
            let idx = dx as usize;
            let mut px = if vx_lut[idx].is_none() {
                fill_px
            } else {
                sample_composed(&base_plan, base_y, ann_plan.as_ref(), ann_y, idx)
            };
            if (h_seam && (dx % 10) < 6) || (v_seam == Some(dx) && (dy % 10) < 6) {
                blend_seam_pixel(&mut px);
            }
            if px[3] < 255 {
                composite_checker(&mut px, dx, dy);
            }
            row[idx * 4..idx * 4 + 4].copy_from_slice(&px);
        }
    }
    draw_outer_border(dst, dst_stride, dw as usize, dh as usize);
}

pub(crate) fn fill_insert_row(row: &mut [u8], dy: u32, fill: [u8; 4]) {
    let (mut even, mut odd) = (fill, fill);
    if fill[3] < 255 {
        let y8 = ((dy / 8) & 1) * 8;
        composite_checker(&mut even, 0, y8);
        composite_checker(&mut odd, 8, y8);
    }
    for (dx, chunk) in row.chunks_exact_mut(4).enumerate() {
        let px = if ((dx as u32 / 8) & 1) == 0 {
            &even
        } else {
            &odd
        };
        chunk.copy_from_slice(px);
    }
}

pub(crate) fn draw_outer_border(dst: &mut [u8], stride: usize, dw: usize, dh: usize) {
    for x in 0..dw {
        blend_slice_border(&mut dst[x * 4..x * 4 + 4]);
        if dh > 1 {
            let off = (dh - 1) * stride + x * 4;
            blend_slice_border(&mut dst[off..off + 4]);
        }
    }
    for y in 1..dh.saturating_sub(1) {
        let row = y * stride;
        blend_slice_border(&mut dst[row..row + 4]);
        if dw > 1 {
            blend_slice_border(&mut dst[row + (dw - 1) * 4..row + dw * 4]);
        }
    }
}

pub(super) fn draw_seam_hint(pixels: &mut [u8], (w, h): (u32, u32), axis: Axis, start: u32) {
    let (horiz, stride) = (axis == Axis::Horizontal, w as usize * 4);
    let (lim, span) = if horiz {
        (h, w as usize)
    } else {
        (w, h as usize)
    };
    let fixed = start.min(lim.saturating_sub(1)) as usize;
    for i in (0..span).filter(|i| i % 10 < 6) {
        let off = if horiz {
            fixed * stride + i * 4
        } else {
            i * stride + fixed * 4
        };
        let mut px: [u8; 4] = pixels[off..off + 4].try_into().unwrap();
        blend_seam_pixel(&mut px);
        pixels[off..off + 4].copy_from_slice(&px);
    }
}

fn seam_position(op: PreviewOp, res: (u32, u32), dst: (u32, u32)) -> Option<(Axis, u32)> {
    let PreviewOp::Cut {
        axis,
        start,
        seam_hint: true,
        ..
    } = op
    else {
        return None;
    };
    let (rlen, dlen) = if axis == Axis::Horizontal {
        (res.1, dst.1)
    } else {
        (res.0, dst.0)
    };
    let pos = u64::from(start.min(rlen.saturating_sub(1)));
    Some((axis, ((pos * u64::from(dlen)) / u64::from(rlen)) as u32))
}

fn result_dims(vis: StripView, op: PreviewOp) -> (u32, u32) {
    let (w, h) = vis.size;
    let span = |axis: Axis, len: u32| {
        if axis == Axis::Horizontal {
            (w, len.max(1))
        } else {
            (len.max(1), h)
        }
    };
    match op {
        PreviewOp::Rect(sub) => (sub.width.max(1), sub.height.max(1)),
        PreviewOp::Reframe { rect, .. } => rect.dimensions().unwrap_or((1, 1)),
        PreviewOp::Cut {
            axis, start, end, ..
        } => {
            let base = if axis == Axis::Horizontal { h } else { w };
            span(axis, base.saturating_sub(end.saturating_sub(start)))
        }
        PreviewOp::Insert { axis, delta, .. } => {
            let base = if axis == Axis::Horizontal { h } else { w };
            span(axis, base.saturating_add(delta))
        }
    }
}

#[inline]
fn scale_coord(v: u32, num: u32, den: u32) -> u32 {
    ((u64::from(v) * u64::from(num)) / u64::from(den.max(1))).min(u64::from(num.saturating_sub(1)))
        as u32
}

#[inline]
fn map_axis(op: PreviewOp, target: Axis, c: u32) -> Option<u32> {
    match op {
        PreviewOp::Rect(s) => {
            Some(c.saturating_add(if target == Axis::Horizontal { s.y } else { s.x }))
        }
        PreviewOp::Cut {
            axis, start, end, ..
        } if axis == target => Some(if c < start {
            c
        } else {
            c.saturating_add(end.saturating_sub(start))
        }),
        PreviewOp::Insert {
            axis, split, delta, ..
        } if axis == target => (c < split).then_some(c).or_else(|| {
            c.checked_sub(split.saturating_add(delta))
                .map(|r| split + r)
        }),
        _ => Some(c),
    }
}

#[inline]
fn luma(px: [u8; 4]) -> u32 {
    (u32::from(px[2]) * 77 + u32::from(px[1]) * 150 + u32::from(px[0]) * 29) >> 8
}

#[inline]
fn blend_seam_pixel(px: &mut [u8; 4]) {
    let tint = if luma(*px) >= 128 { 48u32 } else { 224u32 };
    let out_a = (84 + (u32::from(px[3]) * 171 + 127) / 255).min(255);
    let premul = (tint * 84 + 127) / 255;
    for ch in &mut px[..3] {
        *ch = (premul + (u32::from(*ch) * 171 + 127) / 255).min(out_a) as u8;
    }
    px[3] = out_a as u8;
}

#[inline]
fn blend_slice_border(slice: &mut [u8]) {
    let tint = if luma([slice[0], slice[1], slice[2], slice[3]]) >= 128 {
        [42u32, 23, 15]
    } else {
        [255, 255, 255]
    };
    for i in 0..3 {
        slice[i] = ((tint[i] * 61 + u32::from(slice[i]) * 194 + 127) / 255).min(255) as u8;
    }
    slice[3] = 255;
}
