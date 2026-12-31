//! Graphite chrome, DPI helpers, Direct2D vector primitives, and ClearType
//! GDI text helpers for the native Preferences window and dropdown popup.
use super::pin_layer_tree_paint::gdi_rgb;
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use windows::core::w;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;

use neuro_mini_ui::theme::{Face, Graphite, Interaction};
#[path = "preferences_chrome.rs"]
mod chrome;
#[path = "preferences_segment.rs"]
mod segment;
pub(super) use segment::{draw_segment_track, install_theme_segment, segment_ink, sheet_ink};
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "preferences_segment_tests.rs"]
mod segment_tests;
pub(super) fn focus_color() -> u32 {
    chrome::current().colors().accent
}
pub(super) fn field_color() -> u32 {
    chrome::current().colors().field
}
pub(super) use chrome::Frame;
pub(super) const SURFACE: u32 = Graphite::Dark.colors().background;
pub(super) const PANEL: u32 = 0x1B1F26;
pub(super) const BAR: u32 = 0x1C2026;
pub(super) const PANEL_SUB: u32 = 0x171B21;
pub(super) const CONTROL: u32 = 0x111720;
pub(super) const CONTROL_HOVER: u32 = 0x18222C;
pub(super) const ROW_HOVER: u32 = 0x131922;
pub(super) const LINE: u32 = 0x24282E;
pub(super) const LINE_HOT: u32 = 0x3A4350;
pub(super) const DIVIDER: u32 = 0x1E232B;
pub(super) const TEXT: u32 = 0xF7F8EF;
pub(super) const MUTED: u32 = 0x929A9F;
pub(super) const DISABLED: u32 = 0x555D65;
pub(super) const SIGNAL: u32 = 0xD9FF38;
const SEGMENT_ON: u32 = 0x2B313A;
// A text-only role above the 24-bit RGB range: keep lime on dark selected faces in Light.
const SEGMENT_INK: u32 = (1 << 24) | SIGNAL;
pub(super) const SIGNAL_SOFT: u32 = 0x1F2717;
pub(super) const SIGNAL_LINE: u32 = 0x6E8228;
pub(super) const ON_PRIMARY: u32 = 0x10150E;
pub(super) const DANGER: u32 = 0xF43F5E;
pub(super) const DANGER_SOFT: u32 = 0x2C161D;
const DANGER_HOT: u32 = 0x3D1D27;
pub(super) const DANGER_LINE: u32 = 0x8C3448;
pub(super) const KBD_BEVEL: u32 = 0x3A4350;
pub(super) const SCROLL_THUMB: u32 = 0x3A414B;
pub(super) const SCROLL_THUMB_HOT: u32 = 0x596370;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BtnKind {
    Primary,
    Secondary,
    Segment(bool),
    Danger,
    TabActive,
    Choice,
    TabIdle,
    Chip,
}

pub(super) use otter_core::preferences_model::px;

pub(super) fn pxf(dpi: u32, dip: f32) -> f32 {
    dip * (dpi.max(48) as f32 / 96.0)
}

pub(super) fn d2d_color(hex: u32, alpha: f32) -> D2D1_COLOR_F {
    let hex = chrome::resolve(hex);
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: alpha,
    }
}

pub(super) fn d2d_rect(r: RECT) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left as f32,
        top: r.top as f32,
        right: r.right as f32,
        bottom: r.bottom as f32,
    }
}

pub(super) unsafe fn fill_rect(rt: &ID2D1DCRenderTarget, rc: RECT, hex: u32) {
    if let Ok(b) = rt.CreateSolidColorBrush(&d2d_color(hex, 1.0), None) {
        rt.FillRectangle(&d2d_rect(rc), &b);
    }
}

pub(super) unsafe fn fill_rr(rt: &ID2D1DCRenderTarget, rc: RECT, radius: f32, hex: u32) {
    if let Ok(b) = rt.CreateSolidColorBrush(&d2d_color(hex, 1.0), None) {
        let rr = D2D1_ROUNDED_RECT {
            rect: d2d_rect(rc),
            radiusX: radius,
            radiusY: radius,
        };
        rt.FillRoundedRectangle(&rr, &b);
    }
}

pub(super) unsafe fn stroke_rr(
    rt: &ID2D1DCRenderTarget,
    rc: RECT,
    radius: f32,
    hex: u32,
    width: f32,
) {
    if let Ok(b) = rt.CreateSolidColorBrush(&d2d_color(hex, 1.0), None) {
        let half = width * 0.5;
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rc.left as f32 + half,
                top: rc.top as f32 + half,
                right: rc.right as f32 - half,
                bottom: rc.bottom as f32 - half,
            },
            radiusX: radius,
            radiusY: radius,
        };
        rt.DrawRoundedRectangle(&rr, &b, width, None);
    }
}

pub(super) unsafe fn fill_stroke_rr(
    rt: &ID2D1DCRenderTarget,
    rc: RECT,
    radius: f32,
    fill: u32,
    border: u32,
    width: f32,
) {
    fill_rr(rt, rc, radius, fill);
    stroke_rr(rt, rc, radius, border, width);
}

pub(super) unsafe fn draw_line(
    rt: &ID2D1DCRenderTarget,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    hex: u32,
    width: f32,
) {
    if let Ok(b) = rt.CreateSolidColorBrush(&d2d_color(hex, 1.0), None) {
        rt.DrawLine(
            D2D_POINT_2F { x: x0, y: y0 },
            D2D_POINT_2F { x: x1, y: y1 },
            &b,
            width,
            None,
        );
    }
}

pub(super) unsafe fn draw_dashed_rr(rt: &ID2D1DCRenderTarget, rc: RECT, hex: u32, dpi: u32) {
    let Ok(b) = rt.CreateSolidColorBrush(&d2d_color(hex, 1.0), None) else {
        return;
    };
    let dash = pxf(dpi, 3.0);
    let gap = pxf(dpi, 2.5);
    let step = dash + gap;
    let w = pxf(dpi, 1.0);
    let (l, t, r, bot) = (
        rc.left as f32 + 0.5,
        rc.top as f32 + 0.5,
        rc.right as f32 - 0.5,
        rc.bottom as f32 - 0.5,
    );
    let mut x = l + pxf(dpi, 2.0);
    while x < r - pxf(dpi, 2.0) {
        let x2 = (x + dash).min(r - pxf(dpi, 2.0));
        rt.DrawLine(
            D2D_POINT_2F { x, y: t },
            D2D_POINT_2F { x: x2, y: t },
            &b,
            w,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F { x, y: bot },
            D2D_POINT_2F { x: x2, y: bot },
            &b,
            w,
            None,
        );
        x += step;
    }
    let mut y = t + pxf(dpi, 2.0);
    while y < bot - pxf(dpi, 2.0) {
        let y2 = (y + dash).min(bot - pxf(dpi, 2.0));
        rt.DrawLine(
            D2D_POINT_2F { x: l, y },
            D2D_POINT_2F { x: l, y: y2 },
            &b,
            w,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F { x: r, y },
            D2D_POINT_2F { x: r, y: y2 },
            &b,
            w,
            None,
        );
        y += step;
    }
}

pub(super) unsafe fn draw_chevron(
    rt: &ID2D1DCRenderTarget,
    cx: f32,
    cy: f32,
    half: f32,
    hex: u32,
    dpi: u32,
) {
    let w = pxf(dpi, 1.4);
    draw_line(
        rt,
        cx - half,
        cy - half * 0.45,
        cx,
        cy + half * 0.55,
        hex,
        w,
    );
    draw_line(
        rt,
        cx,
        cy + half * 0.55,
        cx + half,
        cy - half * 0.45,
        hex,
        w,
    );
}

pub(super) unsafe fn draw_close_x(
    rt: &ID2D1DCRenderTarget,
    cx: f32,
    cy: f32,
    half: f32,
    hex: u32,
    dpi: u32,
) {
    let w = pxf(dpi, 1.4);
    draw_line(rt, cx - half, cy - half, cx + half, cy + half, hex, w);
    draw_line(rt, cx + half, cy - half, cx - half, cy + half, hex, w);
}

pub(super) unsafe fn draw_check(
    rt: &ID2D1DCRenderTarget,
    cx: f32,
    cy: f32,
    half: f32,
    hex: u32,
    dpi: u32,
) {
    let w = pxf(dpi, 1.6);
    draw_line(rt, cx - half, cy, cx - half * 0.2, cy + half * 0.8, hex, w);
    draw_line(
        rt,
        cx - half * 0.2,
        cy + half * 0.8,
        cx + half,
        cy - half * 0.65,
        hex,
        w,
    );
}

pub(super) unsafe fn draw_switch(
    rt: &ID2D1DCRenderTarget,
    rc: RECT,
    on: bool,
    hot: bool,
    disabled: bool,
    dpi: u32,
) {
    let h = (rc.bottom - rc.top).max(2) as f32;
    let r = h * 0.5;
    let state = if disabled {
        Interaction::Disabled
    } else if hot {
        Interaction::Hover
    } else {
        Interaction::Idle
    };
    let style = chrome::current().style(Face::Switch { on }, state, false);
    let (fill, knob) = if on && !disabled {
        chrome::switch_on().unwrap_or((style.fill, style.ink))
    } else {
        (style.fill, style.ink)
    };
    let edge = if hot || disabled { style.edge } else { fill };
    fill_stroke_rr(rt, rc, r, fill, edge, pxf(dpi, 1.0));
    let pad = pxf(dpi, 3.0);
    let kr = (h * 0.5 - pad).max(2.0);
    let cx = if on {
        rc.right as f32 - pad - kr
    } else {
        rc.left as f32 + pad + kr
    };
    let cy = (rc.top + rc.bottom) as f32 * 0.5;
    if let Ok(b) = rt.CreateSolidColorBrush(&d2d_color(knob, 1.0), None) {
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: kr,
                radiusY: kr,
            },
            &b,
        );
    }
}

pub(super) unsafe fn draw_select_chrome(
    rt: &ID2D1DCRenderTarget,
    rc: RECT,
    open: bool,
    hot: bool,
    disabled: bool,
    dpi: u32,
) {
    let r = pxf(dpi, 6.0);
    let (fill, border, width) = if disabled {
        (PANEL_SUB, DIVIDER, pxf(dpi, 1.0))
    } else if open {
        (CONTROL_HOVER, focus_color(), pxf(dpi, 1.6))
    } else if hot {
        (CONTROL_HOVER, LINE_HOT, pxf(dpi, 1.0))
    } else {
        (CONTROL, LINE, pxf(dpi, 1.0))
    };
    fill_stroke_rr(rt, rc, r, fill, border, width);
    let cx = rc.right as f32 - pxf(dpi, 13.0);
    let cy = (rc.top + rc.bottom) as f32 * 0.5;
    let chev_col = if disabled {
        DISABLED
    } else if open || hot {
        TEXT
    } else {
        MUTED
    };
    draw_chevron(rt, cx, cy, pxf(dpi, 3.8), chev_col, dpi);
}

pub(super) unsafe fn draw_button_chrome(
    rt: &ID2D1DCRenderTarget,
    rc: RECT,
    kind: BtnKind,
    hot: bool,
    disabled: bool,
    dpi: u32,
) {
    let r = pxf(dpi, 6.0);
    match kind {
        BtnKind::Primary => {
            let state = if disabled {
                Interaction::Disabled
            } else if hot {
                Interaction::Hover
            } else {
                Interaction::Idle
            };
            let style = chrome::current().style(Face::Primary, state, false);
            fill_rr(rt, rc, r, style.fill);
        }
        BtnKind::Secondary => {
            let fill = if disabled {
                PANEL_SUB
            } else if hot {
                CONTROL_HOVER
            } else {
                CONTROL
            };
            let border = if disabled {
                DIVIDER
            } else if hot {
                LINE_HOT
            } else {
                LINE
            };
            fill_stroke_rr(rt, rc, r, fill, border, pxf(dpi, 1.0));
        }
        BtnKind::Segment(active) => segment::draw(rt, rc, active, hot, disabled, dpi),
        BtnKind::Choice => fill_rr(rt, rc, r, SEGMENT_ON),
        BtnKind::Danger => {
            let fill = if disabled {
                PANEL_SUB
            } else if hot {
                DANGER_HOT
            } else {
                DANGER_SOFT
            };
            let border = if disabled { DIVIDER } else { DANGER_LINE };
            fill_stroke_rr(rt, rc, r, fill, border, pxf(dpi, 1.0));
        }
        BtnKind::TabActive => {
            fill_stroke_rr(rt, rc, r, SIGNAL_SOFT, SIGNAL_LINE, pxf(dpi, 1.0));
        }
        BtnKind::TabIdle => {
            if hot {
                fill_rr(rt, rc, r, ROW_HOVER);
            }
        }
        BtnKind::Chip => {
            let fill = if hot { CONTROL_HOVER } else { CONTROL };
            let border = if hot { LINE_HOT } else { LINE };
            fill_stroke_rr(rt, rc, pxf(dpi, 4.0), fill, border, pxf(dpi, 1.0));
        }
    }
}

pub(super) struct Fonts {
    pub(super) body: HFONT,
    pub(super) bold: HFONT,
    pub(super) small: HFONT,
    pub(super) mono: HFONT,
    pub(super) mono_sm: HFONT,
}

impl Fonts {
    pub(super) unsafe fn create(dpi: u32) -> Self {
        let mk = |dip: i32, weight: i32, mono: bool| {
            CreateFontW(
                -px(dpi, dip).max(9),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                if mono {
                    (FIXED_PITCH.0 | FF_MODERN.0) as u32
                } else {
                    (VARIABLE_PITCH.0 | FF_SWISS.0) as u32
                },
                if mono {
                    w!("Consolas")
                } else {
                    w!("Microsoft YaHei UI")
                },
            )
        };
        Self {
            body: mk(13, FW_NORMAL.0 as i32, false),
            bold: mk(13, FW_SEMIBOLD.0 as i32, false),
            small: mk(11, FW_NORMAL.0 as i32, false),
            mono: mk(12, FW_NORMAL.0 as i32, true),
            mono_sm: mk(11, FW_NORMAL.0 as i32, true),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            for f in [self.body, self.bold, self.small, self.mono, self.mono_sm] {
                if !f.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(f.0));
                }
            }
        }
    }
}

pub(super) unsafe fn draw_text(
    dc: HDC,
    font: HFONT,
    mut rc: RECT,
    value: &str,
    hex: u32,
    align: DRAW_TEXT_FORMAT,
) {
    // DrawTextW can read the first UTF-16 unit even with a zero character count.
    if value.is_empty() {
        return;
    }
    let old = SelectObject(dc, HGDIOBJ(font.0));
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, gdi_rgb(chrome::ink(hex)));
    let mut u16s: Vec<u16> = value.encode_utf16().collect();
    DrawTextW(
        dc,
        &mut u16s,
        &mut rc,
        align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    SelectObject(dc, old);
}

pub(super) unsafe fn measure_text(dc: HDC, font: HFONT, value: &str) -> i32 {
    if value.is_empty() {
        return 0;
    }
    let old = SelectObject(dc, HGDIOBJ(font.0));
    let u16s: Vec<u16> = value.encode_utf16().collect();
    let mut sz = SIZE::default();
    let _ = GetTextExtentPoint32W(dc, &u16s, &mut sz);
    SelectObject(dc, old);
    sz.cx
}
