//! Pure Rust lock-free BGRA frame burn-in compositor (ripples + keycap pill).
//! Strictly preserves `bgra[3] = 255` on every pixel for `OpaqueFrame::checked`.
use crate::{
    record_burnin_model::{BurninSnapshot, KeycapVisual, RippleVisual},
    record_webcam_pip::PipCorner,
};

const PLATE_BG: [u8; 3] = [0x2A, 0x17, 0x0F];
const CAP_BG: [u8; 3] = [0x3B, 0x29, 0x1E];
const CAP_EDGE: [u8; 3] = [0x69, 0x55, 0x47];
#[path = "record_burnin_shapes.rs"]
mod shapes;
use shapes::{draw_text, fill_round_rect};

#[inline]
fn blend_opaque(dst: &mut [u8], src: [u8; 3], alpha_0_255: u32) {
    let a = alpha_0_255.min(255);
    let inv = 255 - a;
    for i in 0..3 {
        dst[i] = ((u32::from(src[i]) * a + u32::from(dst[i]) * inv + 127) / 255) as u8;
    }
    dst[3] = 255;
}

pub fn composite(bgra: &mut [u8], width: u32, height: u32, dpi_scale: f32, snap: &BurninSnapshot) {
    composite_with_pip(bgra, width, height, dpi_scale, snap, None);
}

pub fn composite_with_pip(
    bgra: &mut [u8],
    width: u32,
    height: u32,
    dpi_scale: f32,
    snap: &BurninSnapshot,
    pip: Option<(PipCorner, [i32; 4])>,
) {
    let max = i32::MAX as u32;
    if !(1..=max).contains(&width)
        || !(1..=max).contains(&height)
        || (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            != Some(bgra.len())
    {
        return;
    }
    let scale = dpi_scale.clamp(0.5, 4.0);
    for ripple in &snap.ripples {
        draw_ripple(bgra, width, height, ripple);
    }
    if let Some(keycap) = &snap.keycap {
        draw_keycap_pill(bgra, width, height, scale, keycap, snap.last_cursor, pip);
    }
}

fn draw_ripple(bgra: &mut [u8], w: u32, h: u32, r: &RippleVisual) {
    if r.alpha <= 0.01 || r.stroke <= 0.1 || r.radius <= 0.5 {
        return;
    }
    let half_stroke = (r.stroke * 0.5).max(0.5);
    let pad = r.radius + half_stroke + 1.5;
    let x0 = ((r.x - pad).floor() as i32).max(0) as u32;
    let y0 = ((r.y - pad).floor() as i32).max(0) as u32;
    let x1 = ((r.x + pad).ceil() as i32).min(w as i32 - 1).max(0) as u32;
    let y1 = ((r.y + pad).ceil() as i32).min(h as i32 - 1).max(0) as u32;
    let stride = w as usize * 4;
    for y in y0..=y1 {
        let dy = y as f32 + 0.5 - r.y;
        let row = &mut bgra[y as usize * stride..y as usize * stride + stride];
        for x in x0..=x1 {
            let dx = x as f32 + 0.5 - r.x;
            let ring_dist = ((dx * dx + dy * dy).sqrt() - r.radius).abs();
            let cov = (half_stroke + 0.75 - ring_dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let off = x as usize * 4;
                blend_opaque(
                    &mut row[off..off + 4],
                    r.bgra,
                    (cov * r.alpha * 255.0).round() as u32,
                );
            }
        }
    }
}

pub fn keycap_bounds(
    w: u32,
    h: u32,
    scale: f32,
    cap: &KeycapVisual,
    cursor: Option<(f32, f32)>,
    pip: Option<(PipCorner, [i32; 4])>,
) -> Option<[i32; 4]> {
    if cap.alpha <= 0.01 || cap.keys.is_empty() {
        return None;
    }
    let s = scale.clamp(0.5, 4.0);
    let gs = s.round().clamp(1.0, 3.0) as i32;
    let (char_w, char_gap) = (5 * gs, gs);
    let (cap_h, cap_pad_x, cap_gap, plate_pad) = (
        (19.0 * s).round() as i32,
        (6.0 * s).round() as i32,
        (5.0 * s).round() as i32,
        (5.0 * s).round() as i32,
    );
    let mut inner_w = 0i32;
    for (idx, &k) in cap.keys.iter().enumerate() {
        let len = k.chars().count() as i32;
        let tw = len * char_w + (len - 1).max(0) * char_gap;
        inner_w += (tw + cap_pad_x * 2).max(cap_h) + if idx > 0 { cap_gap } else { 0 };
    }
    if cap.repeat > 1 {
        let rep_len = if cap.repeat >= 10 { 3 } else { 2 };
        inner_w += rep_len * (char_w + char_gap) + cap_gap;
    }
    let (plate_w, plate_h) = (inner_w + plate_pad * 2, cap_h + plate_pad * 2);
    let (inset, dodge) = ((14.0 * s).round() as i32, (24.0 * s).round());
    let (left_x, top_y) = (inset, (h as i32 - inset - plate_h).max(0));
    let near_left = cursor.is_some_and(|(cx, cy)| {
        cx >= left_x as f32 - dodge
            && cx <= (left_x + plate_w) as f32 + dodge
            && cy >= top_y as f32 - dodge
            && cy <= (top_y + plate_h) as f32 + dodge
    });
    let right_x = w as i32 - inset - plate_w;
    let force_right = pip.is_some_and(|(corner, _)| corner == PipCorner::BottomLeft);
    let (a, b) = if (force_right || near_left) && right_x > left_x {
        (right_x, left_x)
    } else {
        (left_x, right_x)
    };
    if let Some((_, [px, py, pw, ph])) = pip {
        // Test the live rectangle during corner transitions, too.
        return [(a, top_y), (b, top_y), (a, inset), (b, inset)]
            .into_iter()
            .find_map(|(x, y)| {
                (x >= 0
                    && x + plate_w <= w as i32
                    && y + plate_h <= h as i32
                    && (x + plate_w <= px || px + pw <= x || y + plate_h <= py || py + ph <= y))
                    .then_some([x, y, plate_w, plate_h])
            });
    }
    Some([a, top_y, plate_w, plate_h])
}

fn draw_keycap_pill(
    bgra: &mut [u8],
    w: u32,
    h: u32,
    scale: f32,
    cap: &KeycapVisual,
    cursor: Option<(f32, f32)>,
    pip: Option<(PipCorner, [i32; 4])>,
) {
    let Some([plate_x, top_y, plate_w, plate_h]) = keycap_bounds(w, h, scale, cap, cursor, pip)
    else {
        return;
    };
    let gs = scale.round().clamp(1.0, 3.0) as i32;
    let (char_w, char_gap) = (5 * gs, gs);
    let (cap_h, cap_pad_x, cap_gap, plate_pad) = (
        (19.0 * scale).round() as i32,
        (6.0 * scale).round() as i32,
        (5.0 * scale).round() as i32,
        (5.0 * scale).round() as i32,
    );
    let caps: Vec<(&str, i32)> = cap
        .keys
        .iter()
        .map(|&k| {
            let len = k.chars().count() as i32;
            let tw = len * char_w + (len - 1).max(0) * char_gap;
            (k, (tw + cap_pad_x * 2).max(cap_h))
        })
        .collect();
    let rep = (cap.repeat > 1).then(|| format!("x{}", cap.repeat));
    let rep_w = rep
        .as_ref()
        .map_or(0, |t| t.len() as i32 * (char_w + char_gap) + cap_gap);
    fill_round_rect(
        bgra,
        w,
        h,
        [plate_x, top_y, plate_w, plate_h],
        (7.0 * scale).round(),
        PLATE_BG,
        cap.alpha * 0.88,
        None,
    );
    let (mut cx, cy) = (plate_x + plate_pad, top_y + plate_pad);
    for (label, cw) in caps {
        fill_round_rect(
            bgra,
            w,
            h,
            [cx, cy, cw, cap_h],
            (4.0 * scale).round(),
            CAP_BG,
            cap.alpha * 0.96,
            Some((CAP_EDGE, scale)),
        );
        draw_text(bgra, w, h, [cx, cy, cw, cap_h], gs, label, cap.alpha);
        cx += cw + cap_gap;
    }
    if let Some(ref txt) = rep {
        draw_text(bgra, w, h, [cx, cy, rep_w, cap_h], gs, txt, cap.alpha);
    }
}

#[cfg(test)]
#[path = "record_burnin_render_tests.rs"]
mod tests;
