//! Small GDI primitives with 4×4 sample coverage at their rounded corners.
use super::*;
use std::ffi::c_void;

pub(in crate::desktop) unsafe fn fill(dc: HDC, rc: RECT, rgb: u32) {
    let old = SetDCBrushColor(dc, bgr(rgb));
    FillRect(dc, &rc, HBRUSH(GetStockObject(DC_BRUSH).0));
    SetDCBrushColor(dc, old);
}

pub(in crate::desktop) fn inset(r: RECT, n: i32) -> RECT {
    RECT {
        left: r.left + n,
        top: r.top + n,
        right: r.right - n,
        bottom: r.bottom - n,
    }
}

pub(in crate::desktop) unsafe fn rounded(dc: HDC, rc: RECT, radius: i32, body: u32, edge: u32) {
    rounded_impl(dc, rc, radius, Some(body), edge);
}

pub(super) unsafe fn outline(dc: HDC, rc: RECT, radius: i32, edge: u32) {
    rounded_impl(dc, rc, radius, None, edge);
}

unsafe fn rounded_impl(dc: HDC, rc: RECT, radius: i32, body: Option<u32>, edge: u32) {
    let [w, h] = [rc.right - rc.left, rc.bottom - rc.top];
    if w <= 0 || h <= 0 {
        return;
    }
    let r = radius.clamp(0, w.min(h) / 2);
    // Opaque strips never need rasterization. DIB size is bounded by the corner,
    // not by the dimensions of the window, card, or destination DC.
    let r = r.min(64);
    let [l, t, x, y] = [rc.left, rc.top, rc.right, rc.bottom];
    let rect = |left, top, right, bottom| RECT {
        left,
        top,
        right,
        bottom,
    };
    if let Some(body) = body {
        fill(dc, rect(l + r, t, x - r, y), body);
        fill(dc, rect(l, t + r, l + r, y - r), body);
        fill(dc, rect(x - r, t + r, x, y - r), body);
    }
    if Some(edge) != body {
        fill(dc, rect(l + r, t, x - r, t + 1), edge);
        fill(dc, rect(l + r, y - 1, x - r, y), edge);
        fill(dc, rect(l, t + r, l + 1, y - r), edge);
        fill(dc, rect(x - 1, t + r, x, y - r), edge);
    }
    // A zero radius still needs the four straight edges, but no corner raster.
    if r == 0 {
        return;
    }
    let corner = |xx, yy| {
        let outer = coverage(xx, yy, r, 0);
        let inner = if body == Some(edge) {
            outer
        } else {
            coverage(xx, yy, r, 1)
        };
        match body {
            Some(body) => pixel(body, edge, inner, outer),
            None => pixel(edge, edge, 0, outer - inner),
        }
    };
    unsafe {
        dib(dc, rect(l, t, l + r, t + r), corner);
        dib(dc, rect(x - r, t, x, t + r), |x, y| corner(r - x - 1, y));
        dib(dc, rect(l, y - r, l + r, y), |x, y| corner(x, r - y - 1));
        dib(dc, rect(x - r, y - r, x, y), |x, y| {
            corner(r - x - 1, r - y - 1)
        });
    }
}

fn coverage(x: i32, y: i32, radius: i32, inset: i32) -> u32 {
    // Sample at odd eighths so no sample falls on a pixel boundary.
    let center = radius * 8;
    let limit = ((radius - inset) * 8).max(0).pow(2);
    let mut count = 0;
    for sy in [1, 3, 5, 7] {
        for sx in [1, 3, 5, 7] {
            let dx = x * 8 + sx - center;
            let dy = y * 8 + sy - center;
            count += u32::from(dx * dx + dy * dy < limit);
        }
    }
    count
}

fn pixel(body: u32, edge: u32, inner: u32, outer: u32) -> u32 {
    let c = |shift: u32| {
        ((((body >> shift) & 255) * inner + ((edge >> shift) & 255) * (outer - inner) + 8) / 16)
            << shift
    };
    ((outer * 255 + 8) / 16) << 24 | c(16) | c(8) | c(0)
}

pub(in crate::desktop) fn mix(a: u32, b: u32, step: u32, span: u32) -> u32 {
    [0, 8, 16].into_iter().fold(0, |out, shift| {
        let x = (a >> shift) & 255;
        let y = (b >> shift) & 255;
        out | (((x * (span - step) + y * step + span / 2) / span) << shift)
    })
}

/// A font-independent down mark, limited to the native button's own hit rectangle.
pub(in crate::desktop) unsafe fn combo_chevron(dc: HDC, button: RECT, size: i32, ink: u32) {
    let w = button.right - button.left;
    let h = button.bottom - button.top;
    let d = size.min(w - 2).min(h - 2).min(48);
    if d < 4 {
        return;
    }
    let left = button.left + (w - d) / 2;
    let top = button.top + (h - d) / 2;
    let area = RECT {
        left,
        top,
        right: left + d,
        bottom: top + d,
    };
    dib(dc, area, |x, y| {
        // In eighths of a pixel, fold both arms around the vertical centerline.
        let mut hits = 0;
        for sy in [1, 3, 5, 7] {
            for sx in [1, 3, 5, 7] {
                let dx = (8 * x + sx - 4 * d).abs();
                let dy = 8 * y + sy - 4 * d;
                hits += u32::from((dx + dy - d * 4 / 3).abs() <= d * 3 / 4 && dx - dy <= 4 * d);
            }
        }
        pixel(ink, ink, hits, hits)
    });
}

/// Small diagonal preset tiles; reuse the same premultiplied corner mask as buttons.
pub(in crate::desktop) unsafe fn gradient_tile(
    dc: HDC,
    rc: RECT,
    radius: i32,
    colors: [u32; 2],
    edge: u32,
) {
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    if !(2..=512).contains(&w) || !(2..=512).contains(&h) {
        return;
    }
    let r = radius.clamp(1, w.min(h) / 2);
    dib(dc, rc, |x, y| {
        let (dx, dy) = (x.min(w - 1 - x), y.min(h - 1 - y));
        let (inner, outer) = if dx >= r || dy >= r {
            (if dx == 0 || dy == 0 { 0 } else { 16 }, 16)
        } else {
            (coverage(dx, dy, r, 1), coverage(dx, dy, r, 0))
        };
        let rgb = mix(colors[0], colors[1], (x + y) as u32, (w + h - 2) as u32);
        pixel(rgb, edge, inner, outer)
    });
}

pub(super) unsafe fn swatch(dc: HDC, rc: RECT, first: u32, last: u32, checker: bool) {
    let d = rc.right - rc.left;
    if !(2..=128).contains(&d) || rc.bottom - rc.top != d {
        return;
    }
    dib(dc, rc, |x, y| {
        let edge = |p: i32| p.min(d - p - 1);
        let coverage = coverage(edge(x), edge(y), d / 2, 0);
        let rgb = if checker {
            if (x / 4 + y / 4) % 2 == 0 {
                0x181C24
            } else {
                0x465063
            }
        } else {
            mix(first, last, (x + y) as u32, (2 * (d - 1)) as u32)
        };
        pixel(rgb, rgb, coverage, coverage)
    });
}

/// Draw a circular 4-quadrant aurora gradient swatch with a centered 4-point sparkle star.
pub(super) unsafe fn adaptive_swatch(dc: HDC, rc: RECT) {
    let d = rc.right - rc.left;
    if !(2..=128).contains(&d) || rc.bottom - rc.top != d {
        return;
    }
    let span = (d - 1).max(1) as u32;
    let half = (d as f32 - 1.0) * 0.5;
    let star_r = (d as f32 * 0.34).max(2.5);
    let star_lim = star_r.powf(0.62);
    let mut star_axis = [0.0; 128];
    for (i, power) in star_axis[..d as usize].iter_mut().enumerate() {
        *power = (i as f32 - half).abs().powf(0.62);
    }
    dib(dc, rc, |x, y| {
        let edge = |p: i32| p.min(d - p - 1);
        let cov = coverage(edge(x), edge(y), d / 2, 0);
        let top = mix(0x38BDF8, 0xA855F7, x as u32, span);
        let bot = mix(0xFB7185, 0xF59E0B, x as u32, span);
        let mut rgb = mix(top, bot, y as u32, span);
        let dist = star_axis[x as usize] + star_axis[y as usize];
        if dist < star_lim {
            let alpha =
                (((star_lim - dist) / (star_lim * 0.35)).clamp(0.0, 1.0) * 16.0).round() as u32;
            rgb = mix(rgb, 0xFFFFFF, alpha, 16);
        }
        pixel(rgb, rgb, cov, cov)
    });
}

/// Keep premultiplied BGRA for AlphaBlend; GDI clipping remains authoritative.
unsafe fn dib(dc: HDC, rc: RECT, sample: impl Fn(i32, i32) -> u32) {
    let w = rc.right - rc.left;
    let h = rc.bottom - rc.top;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mem = CreateCompatibleDC(Some(dc));
    if mem.is_invalid() {
        return;
    }
    let mut bits: *mut c_void = std::ptr::null_mut();
    if let Ok(bitmap) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
        if !bits.is_null() {
            let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (w * h) as usize);
            for (i, dst) in pixels.iter_mut().enumerate() {
                let i = i as i32;
                *dst = sample(i % w, i / w);
            }
            let old = SelectObject(mem, HGDIOBJ(bitmap.0));
            let _ = AlphaBlend(
                dc,
                rc.left,
                rc.top,
                w,
                h,
                mem,
                0,
                0,
                w,
                h,
                BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                    ..Default::default()
                },
            );
            let _ = SelectObject(mem, old);
        }
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
    }
    let _ = DeleteDC(mem);
}

#[test]
fn square_outline_keeps_edges_and_preserves_the_center() {
    unsafe {
        let bitmap = crate::software_dib::Bitmap::new(
            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                width: 12,
                height: 10,
            },
        )
        .unwrap();
        let dc = bitmap.dc();
        let r = RECT {
            left: 1,
            top: 1,
            right: 11,
            bottom: 9,
        };
        rounded(dc, r, 0, 0x335566, 0xaabbee);
        for edge in [0xaabbee, 0x554422] {
            if edge != 0xaabbee {
                outline(dc, r, 0, edge);
            }
            for (x, y) in [(1, 1), (5, 1), (10, 5), (5, 8), (1, 5)] {
                assert_eq!(GetPixel(dc, x, y), bgr(edge));
            }
            assert_eq!(GetPixel(dc, 5, 5), bgr(0x335566));
        }
    }
}
