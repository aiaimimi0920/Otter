//! Anti-aliased Direct2D vector glyphs for the full-panel Godot-style SceneTree (matching neuro-mini-ui crispness).
use super::{skin, SIGNAL};
use crate::editor::{
    scene_tree::{FlatSceneRow, SceneRowKind},
    Tool,
};
use windows::Win32::Graphics::Direct2D::{Common::*, *};

pub(super) fn d2d_color(hex: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: alpha,
    }
}

pub(super) unsafe fn draw_chevron(
    rt: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    expanded: bool,
    s: f32,
    hex: u32,
) {
    brush.SetColor(&d2d_color(hex, 1.0));
    let w = 1.4 * s;
    if expanded {
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 3.0 * s,
                y: cy - 1.2 * s,
            },
            D2D_POINT_2F {
                x: cx,
                y: cy + 2.0 * s,
            },
            brush,
            w,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx,
                y: cy + 2.0 * s,
            },
            D2D_POINT_2F {
                x: cx + 3.0 * s,
                y: cy - 1.2 * s,
            },
            brush,
            w,
            None,
        );
    } else {
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 1.2 * s,
                y: cy - 3.0 * s,
            },
            D2D_POINT_2F {
                x: cx + 2.0 * s,
                y: cy,
            },
            brush,
            w,
            None,
        );
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx + 2.0 * s,
                y: cy,
            },
            D2D_POINT_2F {
                x: cx - 1.2 * s,
                y: cy + 3.0 * s,
            },
            brush,
            w,
            None,
        );
    }
}

pub(super) unsafe fn draw_node_icon(
    rt: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    row: &FlatSceneRow,
    dimmed: bool,
    s: f32,
) {
    let ink = if row.selected && row.primary_selected {
        SIGNAL
    } else {
        skin::muted()
    };
    brush.SetColor(&d2d_color(ink, if dimmed { 0.42 } else { 1.0 }));
    match row.kind {
        SceneRowKind::PinRoot => {
            rt.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 4.5 * s,
                    radiusY: 4.5 * s,
                },
                brush,
                1.3 * s,
                None,
            );
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: cx, y: cy },
                    radiusX: 1.8 * s,
                    radiusY: 1.8 * s,
                },
                brush,
            );
        }
        SceneRowKind::RasterLayer => {
            for dy in [-1.6 * s, 1.8 * s] {
                let top = D2D_POINT_2F {
                    x: cx,
                    y: cy + dy - 2.4 * s,
                };
                let right = D2D_POINT_2F {
                    x: cx + 4.4 * s,
                    y: cy + dy,
                };
                let bot = D2D_POINT_2F {
                    x: cx,
                    y: cy + dy + 2.4 * s,
                };
                let left = D2D_POINT_2F {
                    x: cx - 4.4 * s,
                    y: cy + dy,
                };
                for (a, b) in [(top, right), (right, bot), (bot, left), (left, top)] {
                    rt.DrawLine(a, b, brush, 1.2 * s, None);
                }
            }
        }
        SceneRowKind::Annotation(tool) => match tool {
            Tool::Ellipse | Tool::SpotEllipse => {
                rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: 4.0 * s,
                        radiusY: 3.4 * s,
                    },
                    brush,
                    1.3 * s,
                    None,
                );
            }
            Tool::Rectangle
            | Tool::RoundedRectangle
            | Tool::Triangle
            | Tool::Polygon
            | Tool::SpotRect
            | Tool::SpotRounded => {
                rt.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx - 3.8 * s,
                            top: cy - 3.4 * s,
                            right: cx + 3.8 * s,
                            bottom: cy + 3.4 * s,
                        },
                        radiusX: 1.2 * s,
                        radiusY: 1.2 * s,
                    },
                    brush,
                    1.3 * s,
                    None,
                );
            }
            Tool::Arrow | Tool::Line => {
                let a = D2D_POINT_2F {
                    x: cx - 3.5 * s,
                    y: cy + 3.2 * s,
                };
                let b = D2D_POINT_2F {
                    x: cx + 3.5 * s,
                    y: cy - 3.2 * s,
                };
                rt.DrawLine(a, b, brush, 1.4 * s, None);
                rt.DrawLine(
                    b,
                    D2D_POINT_2F {
                        x: cx + 0.3 * s,
                        y: cy - 3.2 * s,
                    },
                    brush,
                    1.3 * s,
                    None,
                );
                rt.DrawLine(
                    b,
                    D2D_POINT_2F {
                        x: cx + 3.5 * s,
                        y: cy,
                    },
                    brush,
                    1.3 * s,
                    None,
                );
            }
            Tool::Text | Tool::Serial => {
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: cx - 3.5 * s,
                        y: cy - 3.4 * s,
                    },
                    D2D_POINT_2F {
                        x: cx + 3.5 * s,
                        y: cy - 3.4 * s,
                    },
                    brush,
                    1.4 * s,
                    None,
                );
                rt.DrawLine(
                    D2D_POINT_2F {
                        x: cx,
                        y: cy - 3.4 * s,
                    },
                    D2D_POINT_2F {
                        x: cx,
                        y: cy + 3.8 * s,
                    },
                    brush,
                    1.4 * s,
                    None,
                );
            }
            Tool::Mosaic | Tool::Blur | Tool::Magnifier => {
                for (dx, dy) in [(-2.2, -2.2), (0.6, -2.2), (-2.2, 0.6), (0.6, 0.6)] {
                    rt.FillRectangle(
                        &D2D_RECT_F {
                            left: cx + dx * s,
                            top: cy + dy * s,
                            right: cx + (dx + 2.0) * s,
                            bottom: cy + (dy + 2.0) * s,
                        },
                        brush,
                    );
                }
            }
            _ => {
                let p0 = D2D_POINT_2F {
                    x: cx - 3.6 * s,
                    y: cy + 2.6 * s,
                };
                let p1 = D2D_POINT_2F {
                    x: cx - 1.0 * s,
                    y: cy - 2.6 * s,
                };
                let p2 = D2D_POINT_2F {
                    x: cx + 1.4 * s,
                    y: cy + 1.8 * s,
                };
                let p3 = D2D_POINT_2F {
                    x: cx + 3.8 * s,
                    y: cy - 2.6 * s,
                };
                for (a, b) in [(p0, p1), (p1, p2), (p2, p3)] {
                    rt.DrawLine(a, b, brush, 1.3 * s, None);
                }
            }
        },
    }
}

pub(super) unsafe fn draw_eye(
    rt: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    row: &FlatSceneRow,
    hovered: bool,
    s: f32,
) {
    let hex = if row.selected && row.primary_selected {
        SIGNAL
    } else if row.visible {
        if hovered {
            skin::text()
        } else {
            skin::muted()
        }
    } else {
        skin::dim()
    };
    brush.SetColor(&d2d_color(hex, 1.0));
    rt.DrawEllipse(
        &D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: 4.6 * s,
            radiusY: 2.7 * s,
        },
        brush,
        1.15 * s,
        None,
    );
    if row.visible {
        rt.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: 1.4 * s,
                radiusY: 1.4 * s,
            },
            brush,
        );
    } else {
        rt.DrawLine(
            D2D_POINT_2F {
                x: cx - 4.4 * s,
                y: cy + 3.2 * s,
            },
            D2D_POINT_2F {
                x: cx + 4.4 * s,
                y: cy - 3.2 * s,
            },
            brush,
            1.2 * s,
            None,
        );
    }
}

pub(super) unsafe fn draw_lock(
    rt: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    row: &FlatSceneRow,
    lock_hovered: bool,
    s: f32,
) {
    let hex = if row.selected && row.primary_selected {
        SIGNAL
    } else if row.locked {
        skin::accent()
    } else if lock_hovered {
        skin::text()
    } else {
        skin::dim()
    };
    brush.SetColor(&d2d_color(hex, 1.0));
    rt.DrawRoundedRectangle(
        &D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cx - 3.3 * s,
                top: cy - 0.5 * s,
                right: cx + 3.3 * s,
                bottom: cy + 4.0 * s,
            },
            radiusX: 1.0 * s,
            radiusY: 1.0 * s,
        },
        brush,
        1.15 * s,
        None,
    );
    let point = |x: f32, y: f32| D2D_POINT_2F {
        x: cx + x * s,
        y: cy + y * s,
    };
    let shackle = [
        point(-2., -0.5),
        point(-2., -3.),
        point(-1., -4.),
        point(1., -4.),
        point(2., -3.),
        point(2., if row.locked { -0.5 } else { -2.5 }),
    ];
    for pair in shackle.windows(2) {
        rt.DrawLine(pair[0], pair[1], brush, 1.15 * s, None);
    }
}

pub(super) unsafe fn draw_chain_link(
    rt: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    hex: u32,
    s: f32,
) {
    brush.SetColor(&d2d_color(hex, 1.0));
    for (dx, dy) in [(-2.1 * s, 1.3 * s), (2.1 * s, -1.3 * s)] {
        rt.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx + dx - 2.6 * s,
                    top: cy + dy - 1.8 * s,
                    right: cx + dx + 2.6 * s,
                    bottom: cy + dy + 1.8 * s,
                },
                radiusX: 1.8 * s,
                radiusY: 1.8 * s,
            },
            brush,
            1.15 * s,
            None,
        );
    }
    rt.DrawLine(
        D2D_POINT_2F {
            x: cx - 1.5 * s,
            y: cy + 0.9 * s,
        },
        D2D_POINT_2F {
            x: cx + 1.5 * s,
            y: cy - 0.9 * s,
        },
        brush,
        1.25 * s,
        None,
    );
}
