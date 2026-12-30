//! Blend only the outside of the export rectangle. Never create false handles at zoom clip edges.
use super::*;
use crate::desktop::modal_shell::aa;
use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;

pub(in crate::desktop::capture_input::long_capture_dialog::overlay) unsafe fn mask(
    dc: HDC,
    stage: RECT,
    crop: RECT,
    active: RECT,
) {
    let Ok(pixel) = crate::software_dib::Bitmap::new(D2D_SIZE_U {
        width: 1,
        height: 1,
    }) else {
        return;
    };
    let blend = |l: i32, t: i32, r: i32, b: i32, alpha| {
        if l < r && t < b {
            let _ = AlphaBlend(
                dc,
                l,
                t,
                r - l,
                b - t,
                pixel.dc(),
                0,
                0,
                1,
                1,
                BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    SourceConstantAlpha: alpha,
                    ..Default::default()
                },
            );
        }
    };
    SetPixel(pixel.dc(), 0, 0, crate::desktop::modal_shell::bgr(0xff6029));
    let RECT {
        left: l,
        top: t,
        right: r,
        bottom: b,
    } = active;
    blend(l, t, r, t + 2, 85);
    blend(l, b - 2, r, b, 85);
    blend(l, t + 2, l + 2, b - 2, 85);
    blend(r - 2, t + 2, r, b - 2, 85);
    SetPixel(pixel.dc(), 0, 0, COLORREF(0x140e08));
    let RECT {
        left: l,
        top: t,
        right: r,
        bottom: b,
    } = stage;
    let x1 = crop.left.clamp(l, r);
    let x2 = crop.right.clamp(l, r);
    let y1 = crop.top.clamp(t, b);
    let y2 = crop.bottom.clamp(t, b);
    blend(l, t, r, y1, 125);
    blend(l, y2, r, b, 125);
    blend(l, y1, x1, y2, 125);
    blend(x2, y1, r, y2, 125);
}
pub(in crate::desktop::capture_input::long_capture_dialog::overlay) unsafe fn handles(
    dc: HDC,
    stage: RECT,
    crop: RECT,
    s: &State,
    dpi: u32,
    accent: u32,
) {
    let g = s.guides.get();
    let pt = center(crop, g);
    if g[0] != 0 && (stage.left..=stage.right).contains(&pt.x) {
        aa::fill(
            dc,
            RECT {
                left: pt.x,
                right: pt.x + 1,
                ..stage
            },
            accent,
        );
    }
    if g[1] != 0 && (stage.top..=stage.bottom).contains(&pt.y) {
        aa::fill(
            dc,
            RECT {
                top: pt.y,
                bottom: pt.y + 1,
                ..stage
            },
            accent,
        );
    }
    for h in HANDLES {
        let POINT { x, y } = center(crop, h);
        if x < stage.left || y < stage.top || x > stage.right || y > stage.bottom {
            continue;
        }
        let half = |a| {
            px(
                if a == 0 {
                    8
                } else if h.contains(&0) {
                    3
                } else {
                    4
                },
                dpi,
            )
        };
        let w = half(h[0]);
        let height = half(h[1]);
        let hot = g != [0, 0] && s.drag.get().is_some_and(|d| d.handle == h);
        aa::rounded(
            dc,
            RECT {
                left: x - w,
                right: x + w,
                top: y - height,
                bottom: y + height,
            },
            px(if h.contains(&0) { 3 } else { 2 }, dpi),
            if hot { accent } else { 0xffffff },
            0x2388ff,
        );
    }
}
