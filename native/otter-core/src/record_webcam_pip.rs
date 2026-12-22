//! Pure SDF anti-aliased Webcam PiP compositor and preview rasterizer.
//! Strictly preserves `bgra[3] == 255` on output frames while supporting
//! Circle/Squircle shapes, S/M/L sizing, 4-corner smoothing, mirror, and VU ring.

#[path = "record_webcam_pip_geometry.rs"]
mod geometry;
pub use geometry::*;

#[inline]
fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) * (1.0 - t) + f32::from(b) * t).round() as u8
}

fn rasterize_pip(
    buf: &mut [u8],
    dim: [u32; 2],
    rect: [i32; 4],
    src: Option<(&[u8], u32)>,
    opts: (PipStyle, u16, f32, bool),
) {
    const FEATHER: f32 = 1.25;
    let (style, vu, dpi, clear) = opts;
    let shadow_r = if clear { rect[0] as f32 } else { 6.0 * dpi };
    let t = if vu > 180 {
        ((f32::from(vu) - 180.0) / 300.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bgr = [
        lerp_u8(0x75, 0x38, t),
        lerp_u8(0x63, 0xFF, t),
        lerp_u8(0x58, 0xD9, t),
    ];
    let (ring_alpha, ring_w) = (0.88 + 0.12 * t, 2.0 * dpi);
    let inner_solid = -(ring_w + 0.5 * FEATHER);
    let ([w, h], [rx, ry, d, _]) = (dim, rect);
    // Keep division: a rounded reciprocal can move an exact half-pixel below
    // the nearest-neighbor midpoint (for example diameter 83).
    let diameter = d.max(1) as f32;
    let (r, cx, cy) = (
        d as f32 * 0.5,
        rx as f32 + d as f32 * 0.5,
        ry as f32 + d as f32 * 0.5,
    );
    let pad = (shadow_r + 2.0).ceil() as i32;
    let (x0, y0) = if clear {
        (0, 0)
    } else {
        ((rx - pad).max(0) as u32, (ry - pad).max(0) as u32)
    };
    let x1 = if clear {
        w
    } else {
        (rx + d + pad).min(w as i32) as u32
    };
    let y1 = if clear {
        h
    } else {
        (ry + d + pad).min(h as i32) as u32
    };
    let sample_cam = |x: u32, sy_off: Option<usize>| -> [u8; 3] {
        match (src, sy_off) {
            (Some((b, side)), Some(row_base)) => {
                let fx = (x as f32 + 0.5 - rx as f32) / diameter;
                let u = if style.mirror { 1.0 - fx } else { fx }.clamp(0.0, 1.0);
                let sx = ((u * (side as f32 - 1.0)).round() as u32).min(side - 1) as usize;
                let so = row_base + sx * 4;
                [b[so], b[so + 1], b[so + 2]]
            }
            _ => [0x1E, 0x16, 0x11],
        }
    };
    let stride = w as usize * 4;
    for y in y0..y1 {
        let (dy, fy) = (y as f32 + 0.5 - cy, (y as f32 + 0.5 - ry as f32) / diameter);
        let sy_off = src.map(|(_, side)| {
            let sy = ((fy.clamp(0.0, 1.0) * (side as f32 - 1.0)).round() as u32).min(side - 1);
            (sy * side) as usize * 4
        });
        let row = &mut buf[y as usize * stride..y as usize * stride + stride];
        for x in x0..x1 {
            let dist = pip_sdf(x as f32 + 0.5 - cx, dy, r, style.shape);
            let off = x as usize * 4;
            if dist >= shadow_r {
                if clear {
                    row[off..off + 4].fill(0);
                }
                continue;
            }
            if dist <= inner_solid {
                let cam = sample_cam(x, sy_off);
                row[off..off + 4].copy_from_slice(&[cam[0], cam[1], cam[2], 255]);
                continue;
            }
            let sh = if dist > 0.0 {
                ((1.0 - dist / shadow_r).powi(2) * 0.36).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let cov = ((0.5 * FEATHER - dist) / FEATHER).clamp(0.0, 1.0);
            let fg = if cov > 0.0 {
                let cam = sample_cam(x, sy_off);
                let rc = ((0.5 * FEATHER + dist + ring_w) / FEATHER).clamp(0.0, 1.0) * ring_alpha;
                let m = |i: usize| lerp_u8(cam[i], bgr[i], rc);
                [m(0), m(1), m(2)]
            } else {
                [0; 3]
            };
            if clear {
                let (a, c) = if cov > 0.0 { (cov, fg) } else { (sh, [0; 3]) };
                let (m0, m1, m2) = (
                    lerp_u8(0, c[0], cov),
                    lerp_u8(0, c[1], cov),
                    lerp_u8(0, c[2], cov),
                );
                row[off..off + 4].copy_from_slice(&[m0, m1, m2, (a * 255.0).round() as u8]);
            } else if sh > 0.0 || cov > 0.0 {
                for c in 0..3 {
                    let b = if sh > 0.0 {
                        lerp_u8(row[off + c], 0, sh)
                    } else {
                        row[off + c]
                    };
                    row[off + c] = if cov > 0.0 { lerp_u8(b, fg[c], cov) } else { b };
                }
                row[off + 3] = 255;
            }
        }
    }
}

pub fn pip_scale_for_zoom(zoom: f32) -> f32 {
    let z = zoom.clamp(1.0, 3.0);
    if z <= 1.05 {
        1.0
    } else {
        let t = ((z - 1.05) / 0.45).clamp(0.0, 1.0);
        1.0 - 0.20 * t
    }
}

/// Return the exact painted bounds for the editor's hit-test, including auto-shrink.
#[allow(clippy::too_many_arguments)]
pub fn composite_edited_pip(
    bgra: &mut [u8],
    canvas: [u32; 2],
    output: [u32; 2],
    src: (&[u8], u32),
    style: PipStyle,
    anchor: (f32, f32),
    vu: u16,
    zoom: f32,
    edit: PipEdit,
) -> Option<PipPlacement> {
    let valid = |[w, h]: [u32; 2]| w.min(h) > 0 && w.max(h) <= 65536;
    if !valid(canvas)
        || !valid(output)
        || !(1..=512).contains(&src.1)
        || bgra.len() != canvas[0] as usize * canvas[1] as usize * 4
        || src.0.len() != (src.1 * src.1 * 4) as usize
    {
        return None;
    }
    let placement = edit.placement(output, canvas, style, anchor, zoom);
    let dpi = (canvas[0] as f32 / output[0] as f32).clamp(0.25, 4.);
    rasterize_pip(
        bgra,
        canvas,
        placement.rect,
        Some(src),
        (style, vu, dpi, false),
    );
    Some(placement)
}

#[allow(clippy::too_many_arguments)]
pub fn composite_webcam_pip_scaled(
    bgra: &mut [u8],
    w: u32,
    h: u32,
    dpi_scale: f32,
    src_bgra: &[u8],
    src_side: u32,
    style: PipStyle,
    anchor_uv: (f32, f32),
    mic_vu: u16,
    zoom: f32,
) {
    let exp = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    let ok = src_side > 0 && src_bgra.len() == (src_side as usize * src_side as usize * 4);
    if w == 0 || h == 0 || bgra.len() != exp || !ok {
        return;
    }
    let dpi = dpi_scale.clamp(0.5, 4.0);
    let mut rect = pip_rect_on_canvas(w, h, dpi, style, anchor_uv);
    let factor = pip_scale_for_zoom(zoom);
    if factor < 0.999 {
        let old_d = rect[2];
        let new_d = ((old_d as f32 * factor).round() as i32).max(24);
        let delta = old_d - new_d;
        // Keep the bubble anchored to its nearest corner while shrinking.
        if anchor_uv.0 > 0.5 {
            rect[0] += delta;
        }
        if anchor_uv.1 > 0.5 {
            rect[1] += delta;
        }
        rect[2] = new_d;
        rect[3] = new_d;
    }
    rasterize_pip(
        bgra,
        [w, h],
        rect,
        Some((src_bgra, src_side)),
        (style, mic_vu, dpi, false),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn composite_webcam_pip(
    bgra: &mut [u8],
    w: u32,
    h: u32,
    dpi_scale: f32,
    src_bgra: &[u8],
    src_side: u32,
    style: PipStyle,
    anchor_uv: (f32, f32),
    mic_vu: u16,
) {
    let exp = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    let ok = src_side > 0 && src_bgra.len() == (src_side as usize * src_side as usize * 4);
    if w == 0 || h == 0 || bgra.len() != exp || !ok {
        return;
    }
    let dpi = dpi_scale.clamp(0.5, 4.0);
    let rect = pip_rect_on_canvas(w, h, dpi, style, anchor_uv);
    rasterize_pip(
        bgra,
        [w, h],
        rect,
        Some((src_bgra, src_side)),
        (style, mic_vu, dpi, false),
    );
}

pub fn render_preview_pbgra(
    out: &mut [u8],
    side: u32,
    dpi_scale: f32,
    src_bgra: Option<(&[u8], u32)>,
    style: PipStyle,
    mic_vu: u16,
) {
    let exp = (side as usize)
        .saturating_mul(side as usize)
        .saturating_mul(4);
    if side < 8 || out.len() != exp {
        return;
    }
    let dpi = dpi_scale.clamp(0.5, 4.0);
    let pad = (6.0 * dpi).ceil() as i32;
    let inner = (side as i32 - pad * 2).max(4);
    let src = src_bgra.filter(|(b, s)| *s > 0 && b.len() == (*s as usize * *s as usize * 4));
    rasterize_pip(
        out,
        [side, side],
        [pad, pad, inner, inner],
        src,
        (style, mic_vu, dpi, true),
    );
}

#[cfg(test)]
#[path = "record_webcam_pip_tests.rs"]
mod record_webcam_pip_tests;
