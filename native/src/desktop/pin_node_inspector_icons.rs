//! Direct2D vector iconography for PinSettings Tab 3 (`节点`) top `3 × 2` buttons and front port-visibility eye toggles.
use super::super::{
    button_visual_scheme::{d2d_color, SIGNAL},
    pin_node_inspector_model::TopSlot,
};
use windows::Win32::Graphics::Direct2D::{Common::*, *};

const TEXT_MUTED: u32 = 0x929a9f;

pub(super) unsafe fn draw_eye_icon(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    s: f32,
    visible: bool,
    enabled: bool,
    hot: bool,
) {
    let col = if hot {
        SIGNAL
    } else if !enabled {
        0x3e454d
    } else if visible {
        TEXT_MUTED
    } else {
        0x555d65
    };
    brush.SetColor(&d2d_color(col, 1.0));
    rt.DrawEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: 5.2 * s,
            radiusY: 3.1 * s,
        },
        brush,
        1.25 * s,
        None,
    );
    if visible {
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 1.6 * s,
                radiusY: 1.6 * s,
            },
            brush,
        );
    } else {
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 4.8 * s,
                y: cy - 3.6 * s,
            },
            D2D_POINT_2F {
                x: cx + 4.8 * s,
                y: cy + 3.6 * s,
            },
            brush,
            1.35 * s,
            None,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_top_icon(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    cell: D2D_RECT_F,
    s: f32,
    slot: TopSlot,
    active: bool,
    rgb: u32,
    dy: f32,
) {
    let cx = (cell.left + cell.right) * 0.5;
    let cy = (cell.top + cell.bottom) * 0.5 + dy;
    brush.SetColor(&d2d_color(rgb, 1.0));
    let sw = 1.45 * s;
    let line = |x0: f32, y0: f32, x1: f32, y1: f32| {
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx + x0 * s,
                y: cy + y0 * s,
            },
            D2D_POINT_2F {
                x: cx + x1 * s,
                y: cy + y1 * s,
            },
            brush,
            sw,
            None,
        );
    };

    match slot {
        TopSlot::Relay => {
            line(-2.0, -6.0, -2.0, 2.0);
            line(-4.6, -0.5, -2.0, 2.2);
            line(0.6, -0.5, -2.0, 2.2);
            line(3.5, -5.0, 6.2, -2.3);
            line(-6.0, 3.0, -6.0, 6.0);
            line(-6.0, 6.0, 6.0, 6.0);
            line(6.0, 6.0, 6.0, 2.5);
        }
        TopSlot::Endpoints => {
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 3.3 * s,
                        top: cy - 5.2 * s,
                        right: cx + 3.3 * s,
                        bottom: cy + 4.8 * s,
                    },
                    radiusX: 1.0 * s,
                    radiusY: 1.0 * s,
                },
                brush,
                sw,
                None,
            );
            for dx in [-6.2, 6.2] {
                rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: cx + dx * s,
                            y: cy - 0.2 * s,
                        },
                        radiusX: 1.4 * s,
                        radiusY: 1.4 * s,
                    },
                    brush,
                    1.3 * s,
                    None,
                );
            }
            if !active {
                line(-6.5, -6.2, 6.5, 6.2);
            }
        }
        TopSlot::Notify => {
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 5.2 * s,
                        top: cy - 4.6 * s,
                        right: cx + 0.8 * s,
                        bottom: cy + 2.8 * s,
                    },
                    radiusX: 2.5 * s,
                    radiusY: 2.5 * s,
                },
                brush,
                sw,
                None,
            );
            line(-6.4, 3.0, 2.0, 3.0);
            line(-2.2, 4.8, -2.2, 5.8);
            line(2.8, -0.5, 6.8, -0.5);
            line(4.8, -2.5, 6.8, -0.5);
            line(4.8, 1.5, 6.8, -0.5);
        }
        TopSlot::Upstream => {
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 6.5 * s,
                        top: cy - 5.8 * s,
                        right: cx + 0.5 * s,
                        bottom: cy + 1.0 * s,
                    },
                    radiusX: 1.2 * s,
                    radiusY: 1.2 * s,
                },
                brush,
                1.3 * s,
                None,
            );
            line(-4.8, -2.3, -3.3, -0.9);
            line(-3.3, -0.9, -1.0, -3.5);
            line(4.2, -2.2, 1.2, 2.2);
            line(1.2, 2.2, 4.4, 2.2);
            line(4.4, 2.2, 2.0, 6.4);
        }
        TopSlot::Parameter => {
            line(-5.8, -3.2, -0.4, -3.2);
            line(-6.2, -0.4, -0.8, -0.4);
            line(-4.4, -5.2, -5.2, 1.8);
            line(-1.8, -5.2, -2.6, 1.8);
            line(4.4, -3.5, 1.2, 1.6);
            line(1.2, 1.6, 4.6, 1.6);
            line(4.6, 1.6, 2.0, 6.2);
        }
        TopSlot::Run => {
            for i in 0..9 {
                let t = i as f32 / 8.0;
                let half_h = (1.0 - t) * 4.6 * s;
                let x = cx + (-3.2 + t * 7.2) * s;
                rt.DrawLine(
                    D2D_POINT_2F { x, y: cy - half_h },
                    D2D_POINT_2F { x, y: cy + half_h },
                    brush,
                    1.35 * s,
                    None,
                );
            }
        }
    }
}
