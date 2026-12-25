//! Vertical stitched long-image PBGRA composer for SOP tutorial guides.
//! Strictly reserves output buffer memory through `otter_core::pixels::reserve`.
use crate::{
    pixels::{self, Pixels},
    sop_document::{draw_bitmap_digits, SopDocument, MAX_SOP_STEPS},
};

const OUTER_PAD: u32 = 24;
const CARD_PAD: u32 = 16;
const CARD_HEADER_H: u32 = 40;
const CARD_GAP: u32 = 20;
const BANNER_H: u32 = 52;
const MIN_CANVAS_W: u32 = 480;
const MAX_DIMENSION: u32 = 16_384;
// 2128 x 16384 including padding leaves room for a live source frame and the PNG encoder.
const MAX_FRAME_WIDTH: u32 = 2048;

const BG_COLOR: [u8; 4] = [0x11, 0x0C, 0x09, 0xFF]; // #090C11 in BGRA
const ACCENT_COLOR: [u8; 4] = [0x38, 0xFF, 0xD9, 0xFF]; // #D9FF38 in BGRA

/// Opaque BGRA colors shared with the native caption renderer. Never spend printer ink on
/// a solid dark page just to preserve the screen theme; frame pixels remain unmodified.
#[derive(Clone, Copy)]
pub struct GuideColors {
    pub background: [u8; 4],
    pub card: [u8; 4],
    pub text: [u8; 4],
    border: [u8; 4],
}
pub const SCREEN: GuideColors = GuideColors {
    background: BG_COLOR,
    card: [0x18, 0x12, 0x0E, 0xFF],
    text: [0xEF, 0xF8, 0xF7, 0xFF],
    border: [0x2E, 0x28, 0x24, 0xFF],
};
pub const PAPER: GuideColors = GuideColors {
    background: [255; 4],
    card: [255; 4],
    text: [0x2A, 0x17, 0x0F, 0xFF],
    border: [0xE1, 0xD5, 0xCB, 0xFF],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SopExportError {
    Empty,
    Geometry,
    Budget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardLayout {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub img_x: u32,
    pub img_y: u32,
    pub img_w: u32,
    pub img_h: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LongImagePlan {
    pub width: u32,
    pub height: u32,
    pub cards: Vec<CardLayout>,
}

/// Pure layout calculator so callers can draw rich DirectWrite captions over the exact card boxes.
pub fn plan_long_image(step_sizes: &[(u32, u32)]) -> Result<LongImagePlan, SopExportError> {
    plan_at_width(step_sizes, MIN_CANVAS_W)
}

fn plan_at_width(
    step_sizes: &[(u32, u32)],
    width_floor: u32,
) -> Result<LongImagePlan, SopExportError> {
    if step_sizes.is_empty() {
        return Err(SopExportError::Empty);
    }
    if step_sizes.len() > MAX_SOP_STEPS {
        return Err(SopExportError::Budget);
    }
    let max_step_w = step_sizes.iter().map(|&(w, _)| w).max().unwrap_or(0);
    let inner_w = max_step_w.max(width_floor.max(MIN_CANVAS_W) - OUTER_PAD * 2 - CARD_PAD * 2);
    let card_w = inner_w
        .checked_add(CARD_PAD * 2)
        .ok_or(SopExportError::Geometry)?;
    let width = card_w
        .checked_add(OUTER_PAD * 2)
        .filter(|&w| w <= MAX_DIMENSION)
        .ok_or(SopExportError::Budget)?;

    let mut y = OUTER_PAD + BANNER_H;
    let mut cards = Vec::with_capacity(step_sizes.len());
    for (idx, &(sw, sh)) in step_sizes.iter().enumerate() {
        if sw == 0 || sh == 0 {
            return Err(SopExportError::Geometry);
        }
        let card_h = CARD_HEADER_H
            .checked_add(sh)
            .and_then(|v| v.checked_add(CARD_PAD))
            .ok_or(SopExportError::Geometry)?;
        let img_x = OUTER_PAD + CARD_PAD + (inner_w.saturating_sub(sw)) / 2;
        cards.push(CardLayout {
            x: OUTER_PAD,
            y,
            width: card_w,
            height: card_h,
            img_x,
            img_y: y + CARD_HEADER_H,
            img_w: sw,
            img_h: sh,
        });
        y = y
            .checked_add(card_h)
            .and_then(|v| {
                v.checked_add(if idx + 1 < step_sizes.len() {
                    CARD_GAP
                } else {
                    OUTER_PAD
                })
            })
            .filter(|&v| v <= MAX_DIMENSION)
            .ok_or(SopExportError::Budget)?;
    }

    crate::viewport::checked_image_bytes(width, y).ok_or(SopExportError::Budget)?;
    Ok(LongImagePlan {
        width,
        height: y,
        cards,
    })
}

/// Allocate the remaining height fairly after reserving every measured caption. Small frames
/// retain their native resolution; only frames above the common height/width caps are shrunk.
pub fn fit_step_sizes(
    sizes: &[(u32, u32)],
    headers: &[u32],
) -> Result<Vec<(u32, u32)>, SopExportError> {
    if sizes.is_empty() {
        return Err(SopExportError::Empty);
    }
    if sizes.len() > MAX_SOP_STEPS
        || (!headers.is_empty() && headers.len() != sizes.len() + 1)
        || sizes
            .iter()
            .any(|&(w, h)| w.min(h) == 0 || w.max(h) > MAX_DIMENSION)
    {
        return Err(SopExportError::Geometry);
    }
    let n = sizes.len() as u32;
    let overhead = OUTER_PAD * 2 + (n - 1) * CARD_GAP + n * CARD_PAD;
    let mut room = MAX_DIMENSION - overhead;
    for index in 0..=sizes.len() {
        let min = if index == 0 { BANNER_H } else { CARD_HEADER_H };
        let header = headers.get(index).copied().unwrap_or(min).max(min);
        room = room.checked_sub(header).ok_or(SopExportError::Budget)?;
    }
    if room < n {
        return Err(SopExportError::Budget);
    }
    let bound = |(w, h): (u32, u32), cap: u32| {
        let height = h.min(cap).min((h * MAX_FRAME_WIDTH / w).max(1));
        let width = ((w * height + h / 2) / h).clamp(1, MAX_FRAME_WIDTH);
        (width, height)
    };
    let (mut lo, mut hi) = (1, room);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let used = sizes.iter().map(|&size| bound(size, mid).1).sum::<u32>();
        if used <= room {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    Ok(sizes.iter().map(|&size| bound(size, lo)).collect())
}

/// Compose a vertical stitched PBGRA long image with obsidian cards, `#D9FF38` serial badges,
/// and exact embedded step images. Strictly budgeted via `otter_core::pixels::reserve`.
pub fn compose_long_image(
    doc: &SopDocument,
    rendered_steps: &[(u32, u32, &[u8])],
) -> Result<(u32, u32, Pixels, LongImagePlan), SopExportError> {
    if doc.steps.is_empty() || rendered_steps.len() != doc.steps.len() {
        return Err(SopExportError::Empty);
    }
    let sizes: Vec<(u32, u32)> = rendered_steps.iter().map(|&(w, h, _)| (w, h)).collect();
    compose_streamed(&sizes, &[], |i| Ok(rendered_steps[i].2), |_, _| Ok(()))
}

/// Own at most one decoded step at a time. The host paints localized text before sealing pixels.
pub fn compose_streamed<B: AsRef<[u8]>>(
    sizes: &[(u32, u32)],
    headers: &[u32],
    load: impl FnMut(usize) -> Result<B, SopExportError>,
    paint: impl FnOnce(&LongImagePlan, &mut [u8]) -> Result<(), SopExportError>,
) -> Result<(u32, u32, Pixels, LongImagePlan), SopExportError> {
    compose_streamed_at_width(sizes, headers, &[], MIN_CANVAS_W, SCREEN, load, paint)
}

/// Keep the width used for DirectWrite even when the final height fit narrows every photo.
pub fn compose_streamed_at_width<B: AsRef<[u8]>>(
    sizes: &[(u32, u32)],
    headers: &[u32],
    numbers: &[usize],
    width_floor: u32,
    colors: GuideColors,
    mut load: impl FnMut(usize) -> Result<B, SopExportError>,
    paint: impl FnOnce(&LongImagePlan, &mut [u8]) -> Result<(), SopExportError>,
) -> Result<(u32, u32, Pixels, LongImagePlan), SopExportError> {
    let mut plan = plan_at_width(sizes, width_floor)?;
    if !headers.is_empty() {
        if headers.len() != sizes.len() + 1 {
            return Err(SopExportError::Geometry);
        }
        let mut extra = headers[0].saturating_sub(BANNER_H);
        for (card, &header) in plan.cards.iter_mut().zip(&headers[1..]) {
            let add = header.saturating_sub(CARD_HEADER_H);
            card.y = card.y.saturating_add(extra);
            card.height = card.height.saturating_add(add);
            extra = extra.saturating_add(add);
            card.img_y = card.img_y.saturating_add(extra);
        }
        plan.height = plan
            .height
            .checked_add(extra)
            .filter(|&h| h <= MAX_DIMENSION)
            .ok_or(SopExportError::Budget)?;
    }
    let byte_len = crate::viewport::checked_image_bytes(plan.width, plan.height)
        .ok_or(SopExportError::Budget)?;
    let lease = pixels::reserve(byte_len).ok_or(SopExportError::Budget)?;
    let mut canvas = vec![0u8; byte_len];
    for px in canvas.chunks_exact_mut(4) {
        px.copy_from_slice(&colors.background);
    }
    let w = plan.width as usize;
    let h = plan.height as usize;

    // Top accent bar inside banner.
    fill_rect(
        &mut canvas,
        w,
        h,
        OUTER_PAD as usize,
        OUTER_PAD as usize,
        4,
        28,
        ACCENT_COLOR,
    );

    for (idx, (card, &(sw, sh))) in plan.cards.iter().zip(sizes).enumerate() {
        let frame = load(idx)?;
        let src = frame.as_ref();
        let expected = (sw as usize)
            .checked_mul(sh as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or(SopExportError::Geometry)?;
        if src.len() != expected {
            return Err(SopExportError::Geometry);
        }
        fill_rect(
            &mut canvas,
            w,
            h,
            card.x as usize,
            card.y as usize,
            card.width as usize,
            card.height as usize,
            colors.card,
        );
        stroke_rect(
            &mut canvas,
            w,
            h,
            card.x as usize,
            card.y as usize,
            card.width as usize,
            card.height as usize,
            colors.border,
        );
        // Serial badge dot inside card header.
        let bx = (card.x + CARD_PAD + 14) as i32;
        let by = (card.y + CARD_HEADER_H / 2) as i32;
        fill_circle(&mut canvas, w, h, bx, by, 14, ACCENT_COLOR);
        let n = numbers.get(idx).copied().unwrap_or(idx + 1);
        draw_bitmap_digits(&mut canvas, w, h, bx, by, &n.to_string(), BG_COLOR);

        // Blit step image rows verbatim.
        let row_bytes = sw as usize * 4;
        for sy in 0..sh as usize {
            let src_off = sy * row_bytes;
            let dst_off = ((card.img_y as usize + sy) * w + card.img_x as usize) * 4;
            canvas[dst_off..dst_off + row_bytes]
                .copy_from_slice(&src[src_off..src_off + row_bytes]);
        }
    }

    paint(&plan, &mut canvas)?;
    Ok((
        plan.width,
        plan.height,
        Pixels::from_reserved(canvas, lease),
        plan,
    ))
}

fn fill_rect(
    buf: &mut [u8],
    cw: usize,
    ch: usize,
    x: usize,
    y: usize,
    rw: usize,
    rh: usize,
    color: [u8; 4],
) {
    let x1 = (x + rw).min(cw);
    let y1 = (y + rh).min(ch);
    for py in y..y1 {
        let row = &mut buf[(py * cw + x) * 4..(py * cw + x1) * 4];
        for px in row.chunks_exact_mut(4) {
            px.copy_from_slice(&color);
        }
    }
}

fn stroke_rect(
    buf: &mut [u8],
    cw: usize,
    ch: usize,
    x: usize,
    y: usize,
    rw: usize,
    rh: usize,
    color: [u8; 4],
) {
    fill_rect(buf, cw, ch, x, y, rw, 1, color);
    fill_rect(buf, cw, ch, x, y + rh.saturating_sub(1), rw, 1, color);
    fill_rect(buf, cw, ch, x, y, 1, rh, color);
    fill_rect(buf, cw, ch, x + rw.saturating_sub(1), y, 1, rh, color);
}

fn fill_circle(buf: &mut [u8], cw: usize, ch: usize, cx: i32, cy: i32, r: i32, color: [u8; 4]) {
    let r2 = r * r;
    for dy in -r..=r {
        let py = cy + dy;
        if py < 0 || py >= ch as i32 {
            continue;
        }
        for dx in -r..=r {
            let px = cx + dx;
            if px >= 0 && px < cw as i32 && dx * dx + dy * dy <= r2 {
                let i = (py as usize * cw + px as usize) * 4;
                buf[i..i + 4].copy_from_slice(&color);
            }
        }
    }
}

#[cfg(test)]
#[path = "sop_export_long_image_tests.rs"]
mod tests;
