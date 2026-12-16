//! Direct2D Scheme B button chrome primitives shared across toolbars, PinSettings Common tab, and Node inspector:
//! - Segmented tabs: continuous `#11161e` recessed groove track + `#2b3523` / `#d9ff38` active capsule.
//! - Stateful toggle switches: `rx = 3 DIP` recessed well + permanent top-right `4 DIP` status LED dot (`#414d5b` unlit / `#d9ff38` lit).
//! - Momentary action triggers: `rx = h/2` raised tactile pill keycap (no LED dot) + top specular highlight + bottom key-travel shadow.
use windows::Win32::Graphics::Direct2D::{Common::*, *};

pub(in crate::desktop) const SURFACE: u32 = 0x090c11;
pub(in crate::desktop) const SIGNAL: u32 = 0xd9ff38;
pub(super) const TAB_TRACK_BG: u32 = 0x11161e;
pub(super) const TAB_TRACK_BORDER: u32 = 0x222831;
pub(super) const TAB_ACTIVE_BG: u32 = 0x2b3523;
pub(super) const TAB_IDLE_FG: u32 = 0x8e979f;
pub(super) const TAB_HOT_FG: u32 = 0xd5dce2;

const TOGGLE_OFF_BG: u32 = 0x0d1218;
const TOGGLE_HOT_BG: u32 = 0x141c25;
const TOGGLE_ON_BG: u32 = 0x263020;
const TOGGLE_ON_HOT_BG: u32 = 0x2e3a27;
const TOGGLE_OFF_BORDER: u32 = 0x242b34;
const TOGGLE_HOT_BORDER: u32 = 0x35404d;
const TOGGLE_DOT_OFF: u32 = 0x414d5b;
pub(in crate::desktop) const TOGGLE_OFF_FG: u32 = 0x9aa2a9;
pub(in crate::desktop) const TOGGLE_HOT_FG: u32 = 0xdce2e8;

const TRIGGER_BG_TOP: u32 = 0x293443;
const TRIGGER_BG_MAIN: u32 = 0x212a36;
const TRIGGER_HOT_MAIN: u32 = 0x2a3545;
const TRIGGER_PRESS_MAIN: u32 = 0x354458;
const TRIGGER_BORDER: u32 = 0x3b4859;
const TRIGGER_HOT_BORDER: u32 = 0x52647a;
const TRIGGER_PRESS_BORDER: u32 = 0x7dd3fc;
const TRIGGER_SHADOW: u32 = 0x05070a;
pub(in crate::desktop) const TRIGGER_FG: u32 = 0xf7f8ef;

const PRIMARY_MAIN: u32 = 0xd8e6f2;
const PRIMARY_HOT: u32 = 0xebf3fa;
const PRIMARY_PRESS: u32 = 0x7dd3fc;
const PRIMARY_BORDER: u32 = 0xf8fafc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) enum SegmentPos {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) enum Role {
    Tab { pos: SegmentPos, active: bool },
    Toggle,
    Trigger { primary: bool },
}

pub(in crate::desktop) fn d2d_color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 255) as f32 / 255.0,
        g: ((rgb >> 8) & 255) as f32 / 255.0,
        b: (rgb & 255) as f32 / 255.0,
        a,
    }
}

pub(in crate::desktop) unsafe fn draw_toggle_cell(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    rect: D2D_RECT_F,
    s: f32,
    active: bool,
    hot: bool,
    enabled: bool,
) {
    let fill = if active {
        if hot && enabled {
            TOGGLE_ON_HOT_BG
        } else {
            TOGGLE_ON_BG
        }
    } else if hot && enabled {
        TOGGLE_HOT_BG
    } else {
        TOGGLE_OFF_BG
    };
    let border = if active {
        SIGNAL
    } else if hot && enabled {
        TOGGLE_HOT_BORDER
    } else {
        TOGGLE_OFF_BORDER
    };
    brush.SetColor(&d2d_color(fill, 1.0));
    rt.FillRoundedRectangle(
        &D2D1_ROUNDED_RECT {
            rect,
            radiusX: 3.0 * s,
            radiusY: 3.0 * s,
        },
        brush,
    );
    if !active {
        brush.SetColor(&d2d_color(0x030508, 0.55));
        rt.DrawLine(
            D2D_POINT_2F {
                x: rect.left + 2.0 * s,
                y: rect.top + 1.2 * s,
            },
            D2D_POINT_2F {
                x: rect.right - 2.0 * s,
                y: rect.top + 1.2 * s,
            },
            brush,
            s,
            None,
        );
    }
    brush.SetColor(&d2d_color(
        border,
        if enabled || active { 0.92 } else { 0.45 },
    ));
    rt.DrawRoundedRectangle(
        &D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.left + 0.5 * s,
                top: rect.top + 0.5 * s,
                right: rect.right - 0.5 * s,
                bottom: rect.bottom - 0.5 * s,
            },
            radiusX: 2.8 * s,
            radiusY: 2.8 * s,
        },
        brush,
        s,
        None,
    );

    let cx = rect.right - 4.4 * s;
    let cy = rect.top + 4.4 * s;
    if active {
        brush.SetColor(&d2d_color(SIGNAL, 0.24));
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 3.2 * s,
                radiusY: 3.2 * s,
            },
            brush,
        );
    }
    brush.SetColor(&d2d_color(
        if active { SIGNAL } else { TOGGLE_DOT_OFF },
        if enabled || active { 1.0 } else { 0.45 },
    ));
    rt.FillEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: 1.85 * s,
            radiusY: 1.85 * s,
        },
        brush,
    );
}

pub(in crate::desktop) unsafe fn draw_trigger_pill(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    rect: D2D_RECT_F,
    s: f32,
    primary: bool,
    hot: bool,
    pressed: bool,
    enabled: bool,
) {
    let h = (rect.bottom - rect.top).max(4.0 * s);
    let r = h * 0.5;
    let press_dy = if pressed && enabled { 1.0 * s } else { 0.0 };
    if !pressed {
        brush.SetColor(&d2d_color(TRIGGER_SHADOW, 0.92));
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rect.left + 0.4 * s,
                    top: rect.top + 1.4 * s,
                    right: rect.right - 0.4 * s,
                    bottom: rect.bottom + 0.6 * s,
                },
                radiusX: r,
                radiusY: r,
            },
            brush,
        );
    }
    let cap = D2D_RECT_F {
        left: rect.left,
        top: rect.top + press_dy,
        right: rect.right,
        bottom: (rect.bottom - 0.8 * s + press_dy).min(rect.bottom),
    };
    let cap_r = ((cap.bottom - cap.top) * 0.5).max(2.0 * s);
    let fill = if primary {
        if !enabled {
            TRIGGER_BG_MAIN
        } else if pressed {
            PRIMARY_PRESS
        } else if hot {
            PRIMARY_HOT
        } else {
            PRIMARY_MAIN
        }
    } else if pressed && enabled {
        TRIGGER_PRESS_MAIN
    } else if hot && enabled {
        TRIGGER_HOT_MAIN
    } else {
        TRIGGER_BG_MAIN
    };
    brush.SetColor(&d2d_color(fill, if enabled { 1.0 } else { 0.55 }));
    rt.FillRoundedRectangle(
        &D2D1_ROUNDED_RECT {
            rect: cap,
            radiusX: cap_r,
            radiusY: cap_r,
        },
        brush,
    );
    if enabled && !pressed {
        let sheen_h = ((cap.bottom - cap.top) * 0.44).max(2.0 * s);
        brush.SetColor(&d2d_color(
            if primary { 0xffffff } else { TRIGGER_BG_TOP },
            if primary { 0.42 } else { 0.65 },
        ));
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cap.left + 1.2 * s,
                    top: cap.top + 0.8 * s,
                    right: cap.right - 1.2 * s,
                    bottom: cap.top + sheen_h,
                },
                radiusX: cap_r * 0.85,
                radiusY: sheen_h * 0.5,
            },
            brush,
        );
    }
    let border = if primary && enabled {
        if pressed {
            TRIGGER_PRESS_BORDER
        } else {
            PRIMARY_BORDER
        }
    } else if pressed && enabled {
        TRIGGER_PRESS_BORDER
    } else if hot && enabled {
        TRIGGER_HOT_BORDER
    } else {
        TRIGGER_BORDER
    };
    brush.SetColor(&d2d_color(border, if enabled { 0.95 } else { 0.45 }));
    rt.DrawRoundedRectangle(
        &D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cap.left + 0.5 * s,
                top: cap.top + 0.5 * s,
                right: cap.right - 0.5 * s,
                bottom: cap.bottom - 0.5 * s,
            },
            radiusX: (cap_r - 0.5 * s).max(1.0),
            radiusY: (cap_r - 0.5 * s).max(1.0),
        },
        brush,
        s,
        None,
    );
}

pub(super) unsafe fn draw_tab_cell(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    w: f32,
    h: f32,
    s: f32,
    pos: SegmentPos,
    active: bool,
) {
    let bleed_l = if pos == SegmentPos::Left {
        0.0
    } else {
        -6.0 * s
    };
    let bleed_r = if pos == SegmentPos::Right {
        w
    } else {
        w + 6.0 * s
    };
    let track = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: bleed_l + 0.5 * s,
            top: 0.5 * s,
            right: bleed_r - 0.5 * s,
            bottom: h - 0.5 * s,
        },
        radiusX: 5.0 * s,
        radiusY: 5.0 * s,
    };
    brush.SetColor(&d2d_color(TAB_TRACK_BG, 1.0));
    rt.FillRoundedRectangle(&track, brush);
    brush.SetColor(&d2d_color(TAB_TRACK_BORDER, 1.0));
    rt.DrawRoundedRectangle(&track, brush, s, None);

    if active {
        brush.SetColor(&d2d_color(TAB_ACTIVE_BG, 1.0));
        rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 1.0 * s,
                    top: 1.0 * s,
                    right: w - 1.0 * s,
                    bottom: h - 1.0 * s,
                },
                radiusX: 4.0 * s,
                radiusY: 4.0 * s,
            },
            brush,
        );
        brush.SetColor(&d2d_color(SIGNAL, 1.0));
        rt.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: 0.5 * s,
                    top: 0.5 * s,
                    right: w - 0.5 * s,
                    bottom: h - 0.5 * s,
                },
                radiusX: 4.0 * s,
                radiusY: 4.0 * s,
            },
            brush,
            s,
            None,
        );
    }
}
