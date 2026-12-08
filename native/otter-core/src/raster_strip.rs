//! Pure BGRA strip-cut, strip-insert, and visible subrect extraction under `checked_image_bytes` and `byte_budget` leases.
use crate::{
    byte_budget::Lease,
    pixels::{self, Pixels},
    viewport::checked_image_bytes,
};

#[path = "raster_strip_preview.rs"]
mod preview;
pub(crate) use preview::{draw_outer_border, fill_insert_row, tap};
pub use preview::{render_preview_into, render_preview_strided, PreviewOp};

pub const MAX_STRIP_EDGE: u32 = 16384;
pub const MIN_STRIP_SPAN: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripError {
    InvalidInput,
    TooSmall,
    DimensionLimit,
    BudgetExceeded,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Clamp a cut span into `[0, len]` ensuring at least `1 px` remains and span `>= 2 px`.
pub fn clamp_cut_range(len: u32, a: u32, b: u32) -> Option<(u32, u32)> {
    if len < 3 {
        return None;
    }
    let start = a.min(b).min(len);
    let mut end = a.max(b).min(len);
    if start == 0 && end >= len {
        end = len - 1;
    }
    let span = end.saturating_sub(start);
    (span >= MIN_STRIP_SPAN && len.saturating_sub(span) >= 1).then_some((start, end))
}

/// Clamp an insert split into `[0, len]` ensuring `delta >= 2` and `len + delta <= 16384`.
pub fn clamp_insert_range(len: u32, split: u32, delta: u32) -> Option<(u32, u32)> {
    if len == 0 || delta < MIN_STRIP_SPAN {
        return None;
    }
    let next = len.checked_add(delta)?;
    (next <= MAX_STRIP_EDGE).then_some((split.min(len), delta))
}

pub fn extract_subrect(
    src: &[u8],
    size: (u32, u32),
    rect: SubRect,
    cancelled: impl Fn() -> bool,
) -> Result<Pixels, StripError> {
    validate_src(src, size)?;
    if rect.width == 0
        || rect.height == 0
        || rect.x.checked_add(rect.width).is_none_or(|r| r > size.0)
        || rect.y.checked_add(rect.height).is_none_or(|b| b > size.1)
    {
        return Err(StripError::InvalidInput);
    }
    let (mut out, lease) = allocate_buffer((rect.width, rect.height), pixels::reserve)?;
    let (src_stride, dst_stride, x_off) = (
        size.0 as usize * 4,
        rect.width as usize * 4,
        rect.x as usize * 4,
    );
    for row in 0..rect.height as usize {
        if cancelled() {
            return Err(StripError::Cancelled);
        }
        let s = (rect.y as usize + row) * src_stride + x_off;
        out.extend_from_slice(&src[s..s + dst_stride]);
    }
    Ok(Pixels::from_reserved(out, lease))
}

pub fn cut_strip(
    src: &[u8],
    size: (u32, u32),
    axis: Axis,
    start: u32,
    end: u32,
    seam_hint: bool,
    cancelled: impl Fn() -> bool,
) -> Result<((u32, u32), Pixels), StripError> {
    validate_src(src, size)?;
    let (w, h) = size;
    let len = if axis == Axis::Horizontal { h } else { w };
    let (start, end) = clamp_cut_range(len, start, end).ok_or(StripError::TooSmall)?;
    let span = end - start;
    let next = if axis == Axis::Horizontal {
        (w, h - span)
    } else {
        (w - span, h)
    };
    let (mut out, lease) = allocate_buffer(next, pixels::reserve)?;
    let stride = w as usize * 4;
    if axis == Axis::Horizontal {
        copy_rows(&mut out, src, stride, (0..start).chain(end..h), &cancelled)?;
    } else {
        let (head, tail) = (start as usize * 4, end as usize * 4);
        for y in 0..h as usize {
            if cancelled() {
                return Err(StripError::Cancelled);
            }
            let row = &src[y * stride..(y + 1) * stride];
            out.extend_from_slice(&row[..head]);
            out.extend_from_slice(&row[tail..]);
        }
    }
    if seam_hint {
        preview::draw_seam_hint(&mut out, next, axis, start);
    }
    if cancelled() {
        return Err(StripError::Cancelled);
    }
    Ok((next, Pixels::from_reserved(out, lease)))
}

pub fn insert_strip(
    src: &[u8],
    size: (u32, u32),
    axis: Axis,
    split: u32,
    delta: u32,
    fill: [u8; 4],
    cancelled: impl Fn() -> bool,
) -> Result<((u32, u32), Pixels), StripError> {
    insert_strip_with(
        src,
        size,
        axis,
        split,
        delta,
        fill,
        pixels::reserve,
        cancelled,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn insert_strip_with(
    src: &[u8],
    size: (u32, u32),
    axis: Axis,
    split: u32,
    delta: u32,
    fill: [u8; 4],
    reserve: impl FnOnce(usize) -> Option<Lease>,
    cancelled: impl Fn() -> bool,
) -> Result<((u32, u32), Pixels), StripError> {
    validate_src(src, size)?;
    let (w, h) = size;
    if delta < MIN_STRIP_SPAN {
        return Err(StripError::TooSmall);
    }
    if fill[..3].iter().any(|&channel| channel > fill[3]) {
        return Err(StripError::InvalidInput);
    }
    let len = if axis == Axis::Horizontal { h } else { w };
    let (split, delta) = clamp_insert_range(len, split, delta).ok_or(StripError::DimensionLimit)?;
    let next = if axis == Axis::Horizontal {
        (w, h + delta)
    } else {
        (w + delta, h)
    };
    let (mut out, lease) = allocate_buffer(next, reserve)?;
    let stride = w as usize * 4;
    if axis == Axis::Horizontal {
        copy_rows(&mut out, src, stride, 0..split, &cancelled)?;
        for _ in 0..delta {
            if cancelled() {
                return Err(StripError::Cancelled);
            }
            fill_pixels(&mut out, fill, w);
        }
        copy_rows(&mut out, src, stride, split..h, &cancelled)?;
    } else {
        let head = split as usize * 4;
        for y in 0..h as usize {
            if cancelled() {
                return Err(StripError::Cancelled);
            }
            let row = &src[y * stride..(y + 1) * stride];
            out.extend_from_slice(&row[..head]);
            fill_pixels(&mut out, fill, delta);
            out.extend_from_slice(&row[head..]);
        }
    }
    if cancelled() {
        return Err(StripError::Cancelled);
    }
    Ok((next, Pixels::from_reserved(out, lease)))
}

fn copy_rows(
    out: &mut Vec<u8>,
    src: &[u8],
    stride: usize,
    rows: impl IntoIterator<Item = u32>,
    cancelled: &impl Fn() -> bool,
) -> Result<(), StripError> {
    for y in rows {
        if cancelled() {
            return Err(StripError::Cancelled);
        }
        let s = y as usize * stride;
        out.extend_from_slice(&src[s..s + stride]);
    }
    Ok(())
}

#[inline]
fn fill_pixels(out: &mut Vec<u8>, fill: [u8; 4], count: u32) {
    for _ in 0..count {
        out.extend_from_slice(&fill);
    }
}

fn validate_src(src: &[u8], size: (u32, u32)) -> Result<(), StripError> {
    (checked_image_bytes(size.0, size.1) == Some(src.len()))
        .then_some(())
        .ok_or(StripError::InvalidInput)
}

pub(crate) fn allocate_buffer(
    size: (u32, u32),
    reserve: impl FnOnce(usize) -> Option<Lease>,
) -> Result<(Vec<u8>, Lease), StripError> {
    if size.0 > MAX_STRIP_EDGE || size.1 > MAX_STRIP_EDGE {
        return Err(StripError::DimensionLimit);
    }
    let bytes = checked_image_bytes(size.0, size.1).ok_or(StripError::DimensionLimit)?;
    let mut lease = reserve(bytes).ok_or(StripError::BudgetExceeded)?;
    let mut out = Vec::new();
    out.try_reserve_exact(bytes)
        .map_err(|_| StripError::BudgetExceeded)?;
    lease
        .grow_to(out.capacity())
        .then_some((out, lease))
        .ok_or(StripError::BudgetExceeded)
}

#[cfg(test)]
#[path = "raster_strip_tests.rs"]
mod tests;
