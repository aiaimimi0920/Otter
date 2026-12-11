//! Straight-alpha stacked card drag preview with Otter signal item-count badge (<= 256x256).
use crate::{
    desktop::drag_preview::{Preview, MAX_EDGE},
    pixels::{reserve, Pixels},
};
use windows::{
    core::{Error, Result},
    Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY},
};

const OFFSET_X: i32 = 8;
const OFFSET_Y: i32 = -8;
const MAX_LAYERS: usize = 3;
const BADGE_BG: [u8; 4] = [0x38, 0xFF, 0xD9, 255]; // #D9FF38 in BGRA
const BADGE_RIM: [u8; 4] = [0x11, 0x0C, 0x09, 245]; // #090C11 in BGRA
const BADGE_INK: [u8; 4] = [0x0C, 0x14, 0x10, 255]; // #10140C in BGRA
const CARD_FRAME: [u8; 4] = [0x44, 0x3B, 0x33, 245]; // #333B44 in BGRA
const CARD_BACKDROP: [u8; 4] = [0x1D, 0x16, 0x12, 255]; // #12161D in BGRA
const SHADOW_COLOR: [u8; 4] = [0, 0, 0, 88];

const DIGITS: [[u8; 7]; 10] = [
    [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
    [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
    [0x0E, 0x11, 0x01, 0x06, 0x01, 0x11, 0x0E],
    [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
    [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
    [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
    [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
    [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
];

/// Compose a single straight-alpha BGRA drag preview for 1..=N items.
/// Single-item drags return `previews[0]` directly with zero extra compositing.
pub(in crate::desktop) fn compose(previews: &[Preview], total_count: usize) -> Result<Preview> {
    if previews.is_empty() || total_count == 0 {
        return Err(Error::new(E_INVALIDARG, "Empty stacked drag preview"));
    }
    for preview in previews.iter().take(MAX_LAYERS) {
        let valid = preview.width > 0
            && preview.height > 0
            && preview.width <= MAX_EDGE
            && preview.height <= MAX_EDGE
            && preview.pixels.len() == (preview.width * preview.height * 4) as usize;
        if !valid {
            return Err(Error::new(E_INVALIDARG, "Invalid drag preview source"));
        }
    }
    if total_count == 1 {
        return Ok(previews[0].clone());
    }
    let layers = previews.len().min(MAX_LAYERS);
    let span = (layers as i32 - 1) * OFFSET_X;
    let (card_w, card_h) = fit_card(previews[0].width, previews[0].height, 204);
    let (left0, top0) = (6, 12 + span);
    let canvas_w = (left0 + card_w + span + 18).min(MAX_EDGE as i32) as u32;
    let canvas_h = (top0 + card_h + 10).min(MAX_EDGE as i32) as u32;
    let size = (canvas_w * canvas_h * 4) as usize;
    let mut lease =
        reserve(size).ok_or_else(|| Error::new(E_OUTOFMEMORY, "Stacked preview budget"))?;
    let mut buf = vec![0u8; size];
    if !lease.grow_to(buf.capacity()) {
        return Err(Error::new(E_OUTOFMEMORY, "Stacked preview capacity"));
    }
    let (cw, ch) = (canvas_w as i32, canvas_h as i32);
    for k in (0..layers).rev() {
        let cx = left0 + k as i32 * OFFSET_X;
        let cy = top0 + k as i32 * OFFSET_Y;
        let inner = [cx + 2, cy + 2, (card_w - 4).max(1), (card_h - 4).max(1)];
        fill_rounded(
            &mut buf,
            cw,
            ch,
            [cx + 2, cy + 3, card_w, card_h],
            8,
            SHADOW_COLOR,
        );
        fill_rounded(&mut buf, cw, ch, [cx, cy, card_w, card_h], 7, CARD_FRAME);
        fill_rounded(&mut buf, cw, ch, inner, 5, CARD_BACKDROP);
        blit_thumbnail(&mut buf, cw, ch, inner, 5, &previews[k]);
    }
    draw_badge(&mut buf, cw, ch, left0 + card_w, top0, total_count);
    unpremultiply_in_place(&mut buf);
    Ok(Preview {
        width: canvas_w,
        height: canvas_h,
        pixels: Pixels::from_reserved(buf, lease),
    })
}

fn fit_card(width: u32, height: u32, max_edge: i32) -> (i32, i32) {
    let edge = width.max(height).max(1) as f64;
    let scale = edge.min(max_edge as f64).max(72.0) / edge;
    (
        ((width as f64 * scale).round() as i32).clamp(48, max_edge),
        ((height as f64 * scale).round() as i32).clamp(48, max_edge),
    )
}

fn rounded_coverage(x: i32, y: i32, [rx, ry, rw, rh]: [i32; 4], radius: i32) -> u8 {
    let rad = radius.clamp(0, rw.min(rh) / 2);
    if rad == 0 {
        return 255;
    }
    let (lx, ly) = (x - rx, y - ry);
    let dx = if lx < rad {
        rad - lx - 1
    } else if lx >= rw - rad {
        lx - (rw - rad)
    } else {
        return 255;
    };
    let dy = if ly < rad {
        rad - ly - 1
    } else if ly >= rh - rad {
        ly - (rh - rad)
    } else {
        return 255;
    };
    let dist = (dx as f32 + 0.5).hypot(dy as f32 + 0.5) - (rad as f32 - 0.5);
    ((1.0 - dist).clamp(0.0, 1.0) * 255.0).round() as u8
}

fn blend_over(dst: &mut [u8], bgra: [u8; 4], cov: u8) {
    let a = (u32::from(bgra[3]) * u32::from(cov) + 127) / 255;
    if a == 0 {
        return;
    }
    let inv = 255 - a;
    for ch in 0..3 {
        let src = (u32::from(bgra[ch]) * a + 127) / 255;
        dst[ch] = (src + (u32::from(dst[ch]) * inv + 127) / 255).min(255) as u8;
    }
    dst[3] = (a + (u32::from(dst[3]) * inv + 127) / 255).min(255) as u8;
}

fn fill_rounded(buf: &mut [u8], cw: i32, ch: i32, r: [i32; 4], radius: i32, bgra: [u8; 4]) {
    for y in r[1].max(0)..(r[1] + r[3]).min(ch) {
        for x in r[0].max(0)..(r[0] + r[2]).min(cw) {
            let cov = rounded_coverage(x, y, r, radius);
            if cov != 0 {
                let off = ((y * cw + x) * 4) as usize;
                blend_over(&mut buf[off..off + 4], bgra, cov);
            }
        }
    }
}

fn blit_thumbnail(buf: &mut [u8], cw: i32, ch: i32, r: [i32; 4], radius: i32, src: &Preview) {
    let scale = (src.width as f64 / r[2].max(1) as f64).max(src.height as f64 / r[3].max(1) as f64);
    let draw_w = ((src.width as f64 / scale).round() as i32).clamp(1, r[2]);
    let draw_h = ((src.height as f64 / scale).round() as i32).clamp(1, r[3]);
    let (ox, oy) = (r[0] + (r[2] - draw_w) / 2, r[1] + (r[3] - draw_h) / 2);
    for y in oy.max(0)..(oy + draw_h).min(ch) {
        let sy = (((y - oy) as u64 * u64::from(src.height)) / draw_h as u64)
            .min(u64::from(src.height - 1)) as usize;
        for x in ox.max(0)..(ox + draw_w).min(cw) {
            let cov = rounded_coverage(x, y, r, radius);
            if cov == 0 {
                continue;
            }
            let sx = (((x - ox) as u64 * u64::from(src.width)) / draw_w as u64)
                .min(u64::from(src.width - 1)) as usize;
            let soff = (sy * src.width as usize + sx) * 4;
            let doff = ((y * cw + x) * 4) as usize;
            blend_over(
                &mut buf[doff..doff + 4],
                src.pixels[soff..soff + 4].try_into().unwrap(),
                cov,
            );
        }
    }
}

fn draw_badge(buf: &mut [u8], cw: i32, ch: i32, anchor_x: i32, anchor_y: i32, count: usize) {
    let label = count.min(999).to_string();
    let text_w = label.len() as i32 * 10 + (label.len() as i32 - 1).max(0) * 2;
    let badge_h = 26;
    let badge_w = (text_w + 16).max(badge_h);
    let bx = (anchor_x - badge_w / 2).clamp(2, (cw - badge_w - 2).max(2));
    let by = (anchor_y - badge_h / 2).clamp(2, (ch - badge_h - 2).max(2));
    fill_rounded(
        buf,
        cw,
        ch,
        [bx - 1, by - 1, badge_w + 2, badge_h + 2],
        14,
        BADGE_RIM,
    );
    fill_rounded(buf, cw, ch, [bx, by, badge_w, badge_h], 13, BADGE_BG);
    let (mut pen_x, pen_y) = (bx + (badge_w - text_w) / 2, by + (badge_h - 14) / 2);
    for byte in label.bytes() {
        if let Some(rows) = byte.checked_sub(b'0').and_then(|i| DIGITS.get(i as usize)) {
            for (ry, &mask) in rows.iter().enumerate() {
                for rx in 0..5 {
                    if mask & (1 << (4 - rx)) != 0 {
                        let px = pen_x + rx * 2;
                        let py = pen_y + ry as i32 * 2;
                        fill_rounded(buf, cw, ch, [px, py, 2, 2], 0, BADGE_INK);
                    }
                }
            }
        }
        pen_x += 12;
    }
}

fn unpremultiply_in_place(buf: &mut [u8]) {
    for px in buf.chunks_exact_mut(4) {
        let a = u32::from(px[3]);
        if a == 0 {
            px.fill(0);
        } else if a < 255 {
            for ch in &mut px[..3] {
                *ch = ((u32::from(*ch) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}
