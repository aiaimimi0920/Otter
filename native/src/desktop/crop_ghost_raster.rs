//! Stateless four-band GDI DIB rasterizer for the outward-expansion desktop ghost popup.
//! Enforces strict `[tx0..tx1, ty0..ty1] \ [vx0..vx1, vy0..vy1]` band clamping and premultiplied BGRA.
use super::region_box::Handle;
use crate::raster_reframe::EdgeColors;
use windows::Win32::Foundation::RECT;

/// Paint semi-transparent outward expansion bands, blue frame, and 8 blue handles into a layered DIB.
pub(super) fn paint_ghost(
    buf: &mut [u8],
    stride: usize,
    (gw, gh): (u32, u32),
    origin: RECT,
    vis: RECT,
    target: RECT,
    colors: EdgeColors,
) {
    let row_bytes = (gw as usize * 4).min(stride);
    for py in 0..gh as usize {
        buf[py * stride..py * stride + row_bytes].fill(0);
    }
    let tx0 = (target.left - origin.left).clamp(0, gw as i32) as usize;
    let tx1 = (target.right - origin.left).clamp(0, gw as i32) as usize;
    let ty0 = (target.top - origin.top).clamp(0, gh as i32) as usize;
    let ty1 = (target.bottom - origin.top).clamp(0, gh as i32) as usize;
    let vx0 = (vis.left - origin.left).clamp(0, gw as i32) as usize;
    let vx1 = (vis.right - origin.left).clamp(0, gw as i32) as usize;
    let vy0 = (vis.top - origin.top).clamp(0, gh as i32) as usize;
    let vy1 = (vis.bottom - origin.top).clamp(0, gh as i32) as usize;

    // Strictly clamp middle vertical range and horizontal band edges into [tx0..tx1, ty0..ty1]
    // so mixed inward-crop + outward-expand boxes never spill color outside the crop box.
    let mid_y0 = vy0.clamp(ty0, ty1);
    let mid_y1 = vy1.clamp(ty0, ty1);
    let left_x1 = vx0.clamp(tx0, tx1);
    let right_x0 = vx1.clamp(tx0, tx1);
    fill_band(buf, stride, origin, (tx0, ty0, tx1, mid_y0), colors.top);
    fill_band(buf, stride, origin, (tx0, mid_y1, tx1, ty1), colors.bottom);
    fill_band(
        buf,
        stride,
        origin,
        (tx0, mid_y0, left_x1, mid_y1),
        colors.left,
    );
    fill_band(
        buf,
        stride,
        origin,
        (right_x0, mid_y0, tx1, mid_y1),
        colors.right,
    );

    // ULW_ALPHA requires premultiplied BGRA (B, G, R <= A) for every pixel.
    let (blue, white) = ([199, 132, 2, 255], [240, 240, 240, 240]);
    let (bx0, by0) = (target.left - origin.left, target.top - origin.top);
    let (bx1, by1) = (
        target.right - origin.left - 1,
        target.bottom - origin.top - 1,
    );
    let sz = (gw, gh);
    draw_rect_outline(buf, stride, sz, (bx0 - 1, by0 - 1, bx1 + 1, by1 + 1), white);
    draw_rect_outline(buf, stride, sz, (bx0, by0, bx1, by1), blue);
    for h in Handle::ALL {
        let (hx, hy) = h.position((bx0 as f32, by0 as f32, bx1 as f32, by1 as f32));
        let (cx, cy) = (hx.round() as i32, hy.round() as i32);
        fill_box(buf, stride, sz, (cx - 3, cy - 3, cx + 3, cy + 3), white);
        draw_rect_outline(buf, stride, sz, (cx - 4, cy - 4, cx + 4, cy + 4), blue);
    }
}

fn fill_band(
    buf: &mut [u8],
    stride: usize,
    origin: RECT,
    (x0, y0, x1, y1): (usize, usize, usize, usize),
    c: [u8; 4],
) {
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    if c[3] != 0 {
        let scale = |v: u8| ((u32::from(v) * 184 + 127) / 255) as u8;
        let a = scale(c[3]);
        let px = [
            scale(c[0]).min(a),
            scale(c[1]).min(a),
            scale(c[2]).min(a),
            a,
        ];
        for py in y0..y1 {
            for dst in buf[py * stride + x0 * 4..py * stride + x1 * 4].chunks_exact_mut(4) {
                dst.copy_from_slice(&px);
            }
        }
    } else {
        for py in y0..y1 {
            let yt = (origin.top + py as i32).div_euclid(8) & 1;
            let row = &mut buf[py * stride..];
            for px in x0..x1 {
                let v = if (((origin.left + px as i32).div_euclid(8) & 1) ^ yt) == 0 {
                    136
                } else {
                    104
                };
                row[px * 4..px * 4 + 4].copy_from_slice(&[v, v, v, 150]);
            }
        }
    }
}

fn fill_box(
    buf: &mut [u8],
    stride: usize,
    (gw, gh): (u32, u32),
    (x0, y0, x1, y1): (i32, i32, i32, i32),
    c: [u8; 4],
) {
    for y in y0.max(0)..=y1.min(gh as i32 - 1) {
        let row = &mut buf[y as usize * stride..];
        for x in x0.max(0)..=x1.min(gw as i32 - 1) {
            row[x as usize * 4..x as usize * 4 + 4].copy_from_slice(&c);
        }
    }
}

fn draw_rect_outline(
    buf: &mut [u8],
    stride: usize,
    sz: (u32, u32),
    (x0, y0, x1, y1): (i32, i32, i32, i32),
    c: [u8; 4],
) {
    if x1 >= x0 && y1 >= y0 {
        fill_box(buf, stride, sz, (x0, y0, x1, y0), c);
        fill_box(buf, stride, sz, (x0, y1, x1, y1), c);
        fill_box(buf, stride, sz, (x0, y0, x0, y1), c);
        fill_box(buf, stride, sz, (x1, y0, x1, y1), c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_inward_top_bottom_and_outward_left_never_bleeds_or_leaves_trails_outside_box() {
        let stride = 256 * 4;
        let mut buf = vec![0xAAu8; stride * 160];
        let origin = RECT {
            left: 60,
            top: 94,
            right: 306,
            bottom: 216,
        };
        let vis = RECT {
            left: 100,
            top: 100,
            right: 300,
            bottom: 200,
        };
        let colors = EdgeColors::uniform([200, 180, 160, 255]);
        for (l, t, r, b) in [(66, 125, 240, 175), (84, 138, 220, 166)] {
            let target = RECT {
                left: l,
                top: t,
                right: r,
                bottom: b,
            };
            paint_ghost(&mut buf, stride, (246, 122), origin, vis, target, colors);
            for py in 0..122usize {
                let sy = origin.top + py as i32;
                for px in 0..246usize {
                    let sx = origin.left + px as i32;
                    let p = &buf[py * stride + px * 4..py * stride + px * 4 + 4];
                    assert!(p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);
                    if sx < l - 5 || sx > r + 4 || sy < t - 5 || sy > b + 4 {
                        assert_eq!(p, &[0, 0, 0, 0], "pixel bled outside box at ({sx},{sy})");
                    }
                }
            }
        }
    }
}
