//! Double-buffered Direct2D + ClearType recessed status wells (`StatusWell`) for the
//! 125 DIP PinSettings sidebar: Loom connection lamp (`217`), delivery receipt (`229`),
//! receive source ID (`219` in receive mode only), and receive policy label (`220`).
use super::d2d_color;
use crate::desktop::{
    pin_layer_tree_paint::{gdi_rgb, with_d2d},
    pin_settings::frame::{
        status_mask, status_well_value, HAS_RECEIVE_SOURCE, LOOM_CONNECTED, LOOM_CONNECTING,
        LOOM_STATE_MASK, RECEIPT_PENDING, RECEIVE_MODE,
    },
};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Gdi::*,
        },
        UI::{Controls::DRAWITEMSTRUCT, HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
};

const WELL_BG: u32 = 0x0d1218;

struct WellStyle {
    dot: Option<u32>,
    dot_glow: bool,
    bg: u32,
    border: u32,
    fg: u32,
    center: bool,
}

fn px(v: i32, dpi: u32) -> i32 {
    ((i64::from(v) * i64::from(dpi.max(96)) + 48) / 96) as i32
}

fn classify(field_id: u16, mask: usize) -> Option<WellStyle> {
    match field_id {
        217 => Some(match mask & LOOM_STATE_MASK {
            LOOM_CONNECTED => WellStyle {
                dot: Some(0x22c55e),
                dot_glow: true,
                bg: WELL_BG,
                border: 0x213a2c,
                fg: 0xf7f8ef,
                center: false,
            },
            LOOM_CONNECTING => WellStyle {
                dot: Some(0x38bdf8),
                dot_glow: true,
                bg: WELL_BG,
                border: 0x1e3a4c,
                fg: 0xbae6fd,
                center: false,
            },
            _ => WellStyle {
                dot: Some(0x475569),
                dot_glow: false,
                bg: WELL_BG,
                border: 0x1e2734,
                fg: 0x9aa2a9,
                center: false,
            },
        }),
        229 => Some(if mask & RECEIPT_PENDING != 0 {
            WellStyle {
                dot: Some(0xf59e0b),
                dot_glow: true,
                bg: WELL_BG,
                border: 0x4a3516,
                fg: 0xfde68a,
                center: false,
            }
        } else {
            WellStyle {
                dot: Some(0x22c55e),
                dot_glow: true,
                bg: WELL_BG,
                border: 0x1e3f2d,
                fg: 0x86efac,
                center: false,
            }
        }),
        // Sender mode (`RECEIVE_MODE == 0`) uses field 219 as a pure 18 DIP icon; keep native icon draw.
        219 if mask & RECEIVE_MODE != 0 => Some(if mask & HAS_RECEIVE_SOURCE != 0 {
            WellStyle {
                dot: Some(0x38bdf8),
                dot_glow: true,
                bg: WELL_BG,
                border: 0x1e3a4c,
                fg: 0xbae6fd,
                center: false,
            }
        } else {
            WellStyle {
                dot: Some(0x475569),
                dot_glow: false,
                bg: WELL_BG,
                border: 0x1e2734,
                fg: 0x7c8796,
                center: false,
            }
        }),
        220 => Some(WellStyle {
            dot: None,
            dot_glow: false,
            bg: WELL_BG,
            border: 0x1e2734,
            fg: 0x8e979f,
            center: true,
        }),
        _ => None,
    }
}

pub(super) unsafe fn paint(viewport: HWND, item: &DRAWITEMSTRUCT, field_id: u16) -> bool {
    let Some(style) = classify(field_id, status_mask(viewport)) else {
        return false;
    };
    let (surface, style, shade) = {
        let c = crate::desktop::strip_theme::current().colors();
        (
            c.panel,
            WellStyle {
                bg: c.low,
                fg: c.text,
                border: c.edge,
                ..style
            },
            c.line,
        )
    };
    let w = item.rcItem.right - item.rcItem.left;
    let h = item.rcItem.bottom - item.rcItem.top;
    if w <= 0 || h <= 0 {
        return false;
    }
    let mem = CreateCompatibleDC(Some(item.hDC));
    if mem.is_invalid() {
        return false;
    }
    let bmp = CreateCompatibleBitmap(item.hDC, w, h);
    if bmp.is_invalid() {
        let _ = DeleteDC(mem);
        return false;
    }
    let old_bmp = SelectObject(mem, HGDIOBJ(bmp.0));
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let dpi = GetDpiForWindow(viewport).max(96);
    let s = dpi as f32 / 96.0;

    let bg_brush = CreateSolidBrush(gdi_rgb(surface));
    FillRect(mem, &local, bg_brush);
    let _ = DeleteObject(HGDIOBJ(bg_brush.0));

    let _ = with_d2d(|rt| {
        if rt.BindDC(mem, &local).is_err() {
            return;
        }
        let Ok(brush) = rt.CreateSolidColorBrush(&d2d_color(surface, 1.0), None) else {
            return;
        };
        rt.BeginDraw();
        rt.Clear(Some(&d2d_color(surface, 1.0)));
        let inset = 0.5 * s;
        let well = D2D_RECT_F {
            left: inset,
            top: inset,
            right: (w as f32 - inset).max(inset + 1.0),
            bottom: (h as f32 - inset).max(inset + 1.0),
        };
        let rr = D2D1_ROUNDED_RECT {
            rect: well,
            radiusX: 4.0 * s,
            radiusY: 4.0 * s,
        };
        brush.SetColor(&d2d_color(style.bg, 1.0));
        rt.FillRoundedRectangle(&rr, &brush);
        brush.SetColor(&d2d_color(shade, 0.55));
        rt.DrawLine(
            D2D_POINT_2F {
                x: well.left + 2.5 * s,
                y: well.top + 1.1 * s,
            },
            D2D_POINT_2F {
                x: (well.right - 2.5 * s).max(well.left + 2.5 * s),
                y: well.top + 1.1 * s,
            },
            &brush,
            1.0 * s,
            None,
        );
        brush.SetColor(&d2d_color(style.border, 1.0));
        rt.DrawRoundedRectangle(&rr, &brush, 1.0 * s, None);

        if let Some(dot_rgb) = style.dot {
            let cx = 8.0 * s;
            let cy = h as f32 * 0.5;
            if style.dot_glow {
                brush.SetColor(&d2d_color(dot_rgb, 0.24));
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: 4.4 * s,
                        radiusY: 4.4 * s,
                    },
                    &brush,
                );
            }
            brush.SetColor(&d2d_color(dot_rgb, 1.0));
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 2.6 * s,
                    radiusY: 2.6 * s,
                },
                &brush,
            );
        }
        let _ = rt.EndDraw(None, None);
    });
    let _ = GdiFlush();

    let mut wide: Vec<u16> = status_well_value(viewport, field_id)
        .unwrap_or_else(|| {
            let mut buf = [0u16; 256];
            let n = (GetWindowTextW(item.hwndItem, &mut buf) as usize).min(buf.len());
            String::from_utf16_lossy(&buf[..n])
        })
        .encode_utf16()
        .collect();
    if !wide.is_empty() {
        let font = CreateFontW(
            -px(12, dpi).max(10),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (VARIABLE_PITCH.0 | FF_SWISS.0) as u32,
            w!("Segoe UI"),
        );
        let font_obj = if font.is_invalid() {
            GetStockObject(DEFAULT_GUI_FONT)
        } else {
            HGDIOBJ(font.0)
        };
        let old_font = SelectObject(mem, font_obj);
        SetBkMode(mem, TRANSPARENT);
        SetTextColor(mem, gdi_rgb(style.fg));
        let mut rc = if style.dot.is_some() {
            RECT {
                left: px(15, dpi),
                top: 0,
                right: (w - px(5, dpi)).max(px(16, dpi)),
                bottom: h,
            }
        } else {
            RECT {
                left: px(4, dpi),
                top: 0,
                right: (w - px(4, dpi)).max(px(5, dpi)),
                bottom: h,
            }
        };
        let align = if style.center { DT_CENTER } else { DT_LEFT };
        let _ = DrawTextW(
            mem,
            &mut wide,
            &mut rc,
            align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        let _ = SelectObject(mem, old_font);
        if !font.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(font.0));
        }
    }

    let ok = BitBlt(
        item.hDC,
        item.rcItem.left,
        item.rcItem.top,
        w,
        h,
        Some(mem),
        0,
        0,
        SRCCOPY,
    )
    .is_ok();
    let _ = SelectObject(mem, old_bmp);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
    ok
}
