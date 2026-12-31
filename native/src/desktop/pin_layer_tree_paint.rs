//! Seamless full-panel Direct2D + ClearType painter for the PinSettings Layers tab, sharing neuro-mini-ui's exact palette and control geometry.
#[path = "pin_layer_tree_footer.rs"]
mod footer;
#[path = "pin_layer_tree_icons.rs"]
mod icons;
#[path = "pin_layer_tree_layout.rs"]
pub(super) mod layout;
#[path = "pin_layer_tree_row_paint.rs"]
mod row_paint;
pub(super) use layout::{compute_layout, hit_test, px, HitPart, Layout, Snapshot};

use super::button_visual_scheme::SIGNAL;
use super::chrome_skin as skin;
use crate::win_prelude::gdi::*;
use icons::d2d_color;
use std::cell::RefCell;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

// Legacy PropertyPanel fallbacks only. Resolve roles on every paint: the same
// child HWND and D2D target survive a live appearance switch.

pub(in crate::desktop) const fn gdi_rgb(hex: u32) -> COLORREF {
    COLORREF(((hex & 0xff) << 16) | (hex & 0xff00) | ((hex >> 16) & 0xff))
}

struct CachedD2D {
    target: ID2D1DCRenderTarget,
}

thread_local! {
    static D2D_PAINTER: RefCell<Option<CachedD2D>> = const { RefCell::new(None) };
}

pub(in crate::desktop) unsafe fn with_d2d(f: impl FnOnce(&ID2D1DCRenderTarget)) -> bool {
    D2D_PAINTER.with(|slot| {
        let mut guard = slot.borrow_mut();
        if guard.is_none() {
            let Ok(factory) =
                D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
            else {
                return false;
            };
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_IGNORE,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let Ok(target) = factory.CreateDCRenderTarget(&props) else {
                return false;
            };
            *guard = Some(CachedD2D { target });
        }
        if let Some(d2d) = guard.as_ref() {
            f(&d2d.target);
            true
        } else {
            false
        }
    })
}

pub(super) unsafe fn ui_font(dpi: u32, size: i32, bold: bool) -> HFONT {
    CreateFontW(
        -px(size, dpi),
        0,
        0,
        0,
        if bold {
            FW_SEMIBOLD.0 as i32
        } else {
            FW_NORMAL.0 as i32
        },
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        DEFAULT_PITCH.0 as u32,
        w!("Segoe UI"),
    )
}

pub(super) unsafe fn paint(hdc: HDC, client: RECT, snap: &Snapshot, dpi: u32) {
    let w = (client.right - client.left).max(1);
    let h = (client.bottom - client.top).max(1);
    let mem = CreateCompatibleDC(Some(hdc));
    if mem.is_invalid() {
        return;
    }
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    if bmp.is_invalid() {
        let _ = DeleteDC(mem);
        return;
    }
    let old_bmp = SelectObject(mem, bmp.into());
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let geom = compute_layout(local, dpi);
    let s = dpi.max(96) as f32 / 96.0;

    let surface = skin::panel();
    let mut drew_d2d = false;
    with_d2d(|rt| {
        if rt.BindDC(mem, &local).is_err() {
            return;
        }
        let Ok(brush) = rt.CreateSolidColorBrush(&d2d_color(skin::text(), 1.0), None) else {
            return;
        };
        rt.BeginDraw();
        rt.Clear(Some(&d2d_color(surface, 1.0)));

        brush.SetColor(&d2d_color(skin::line(), 1.0));
        let y = geom.top_divider_y as f32 + 0.5 * s;
        rt.DrawLine(
            D2D_POINT_2F { x: 0.0, y },
            D2D_POINT_2F { x: w as f32, y },
            &brush,
            s,
            None,
        );

        let content_h = (snap.rows.len() as i32) * geom.row_h;
        let view_h = (geom.tree.bottom - geom.tree.top).max(1);
        let has_scroll = content_h > view_h;
        let row_right = if has_scroll {
            (geom.tree.right - px(6, dpi)).max(geom.tree.left + 8)
        } else {
            geom.tree.right
        };

        rt.PushAxisAlignedClip(
            &D2D_RECT_F {
                left: geom.tree.left as f32,
                top: geom.tree.top as f32,
                right: geom.tree.right as f32,
                bottom: geom.tree.bottom as f32,
            },
            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        );
        let base_y = geom.tree.top - snap.scroll;
        for (idx, row) in snap.rows.iter().enumerate() {
            let top = base_y + (idx as i32) * geom.row_h;
            let bottom = top + geom.row_h;
            if bottom < geom.tree.top || top > geom.tree.bottom {
                continue;
            }
            let rr = RECT {
                left: geom.tree.left,
                top,
                right: row_right,
                bottom: bottom - px(2, dpi).max(1),
            };
            row_paint::draw_row_d2d(rt, &brush, rr, idx, row, snap, s, dpi);
        }
        if let Some((_, thumb, _, _)) =
            layout::scrollbar_metrics(&geom, snap.rows.len(), snap.scroll, dpi)
        {
            brush.SetColor(&d2d_color(skin::scroll(), 1.0));
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: thumb.left as f32,
                        top: thumb.top as f32,
                        right: thumb.right as f32,
                        bottom: thumb.bottom as f32,
                    },
                    radiusX: 1.5 * s,
                    radiusY: 1.5 * s,
                },
                &brush,
            );
        }
        rt.PopAxisAlignedClip();
        footer::draw(rt, &brush, &geom, snap, s);
        drew_d2d = rt.EndDraw(None, None).is_ok();
    });

    if !drew_d2d {
        SetDCBrushColor(mem, gdi_rgb(surface));
        FillRect(mem, &local, HBRUSH(GetStockObject(DC_BRUSH).0));
    }

    let _ = SetBkMode(mem, TRANSPARENT);
    let font = ui_font(dpi, 12, false);
    let bold_font = ui_font(dpi, 12, true);
    let old_font = SelectObject(mem, font.into());

    let content_h = (snap.rows.len() as i32) * geom.row_h;
    let view_h = (geom.tree.bottom - geom.tree.top).max(1);
    let row_right = if content_h > view_h {
        (geom.tree.right - px(6, dpi)).max(geom.tree.left + 8)
    } else {
        geom.tree.right
    };

    let saved = SaveDC(mem);
    let _ = IntersectClipRect(
        mem,
        geom.tree.left,
        geom.tree.top,
        geom.tree.right,
        geom.tree.bottom,
    );
    let base_y = geom.tree.top - snap.scroll;
    for (idx, row) in snap.rows.iter().enumerate() {
        let top = base_y + (idx as i32) * geom.row_h;
        let bottom = top + geom.row_h;
        if bottom < geom.tree.top || top > geom.tree.bottom {
            continue;
        }
        let rr = RECT {
            left: geom.tree.left,
            top,
            right: row_right,
            bottom: bottom - px(2, dpi).max(1),
        };
        row_paint::draw_row_text(mem, rr, row, snap, font, bold_font, dpi);
    }
    let _ = RestoreDC(mem, saved);

    let _ = SelectObject(mem, old_font);
    let _ = DeleteObject(font.into());
    let _ = DeleteObject(bold_font.into());

    let _ = BitBlt(hdc, client.left, client.top, w, h, Some(mem), 0, 0, SRCCOPY);
    let _ = SelectObject(mem, old_bmp);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
}
