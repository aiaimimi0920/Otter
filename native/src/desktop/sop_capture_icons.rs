//! Pure Direct2D `16x16` DIP vector icons for the 38 DIP Tutorial Capture floating capsule.
use windows::Win32::Graphics::Direct2D::{Common::*, *};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HudButton {
    Scope,
    CropMode,
    Pause,
    Snap,
    Finish,
    Cancel,
}

impl HudButton {
    pub(super) const ALL: [Self; 6] = [
        Self::Scope,
        Self::CropMode,
        Self::Pause,
        Self::Snap,
        Self::Finish,
        Self::Cancel,
    ];

    pub(super) fn tooltip_key(self, is_window: bool, is_focus: bool, paused: bool) -> &'static str {
        match self {
            Self::Scope => {
                if is_window {
                    "sop-hud-scope-window"
                } else {
                    "sop-hud-scope-region"
                }
            }
            Self::CropMode => {
                if is_focus {
                    "sop-hud-view-focus"
                } else {
                    "sop-hud-view-full"
                }
            }
            Self::Pause => {
                if paused {
                    "sop-hud-resume"
                } else {
                    "sop-hud-pause"
                }
            }
            Self::Snap => "sop-hud-snap",
            Self::Finish => "sop-hud-finish",
            Self::Cancel => "sop-hud-cancel",
        }
    }
}

/// Draw crisp centered 16x16 DIP icon stroke/fill using the shared brush.
pub(super) unsafe fn draw_icon(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    button: HudButton,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
    is_window: bool,
    is_focus: bool,
    paused: bool,
) {
    brush.SetColor(&color);
    let pt = |dx: f32, dy: f32| D2D_POINT_2F {
        x: cx + dx,
        y: cy + dy,
    };
    match button {
        HudButton::Scope => {
            if is_window {
                let r = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 6.0,
                        top: cy - 5.0,
                        right: cx + 6.0,
                        bottom: cy + 5.0,
                    },
                    radiusX: 1.5,
                    radiusY: 1.5,
                };
                target.DrawRoundedRectangle(&r, brush, 1.4, None);
                target.DrawLine(pt(-6.0, -2.0), pt(6.0, -2.0), brush, 1.2, None);
            } else {
                for (dx, dy, sx, sy) in [
                    (-6.0, -5.0, 1.0, 1.0),
                    (6.0, -5.0, -1.0, 1.0),
                    (-6.0, 5.0, 1.0, -1.0),
                    (6.0, 5.0, -1.0, -1.0),
                ] {
                    target.DrawLine(pt(dx, dy), pt(dx + 3.0 * sx, dy), brush, 1.4, None);
                    target.DrawLine(pt(dx, dy), pt(dx, dy + 3.0 * sy), brush, 1.4, None);
                }
            }
        }
        HudButton::CropMode => {
            let outer = D2D_RECT_F {
                left: cx - 5.5,
                top: cy - 4.5,
                right: cx + 5.5,
                bottom: cy + 4.5,
            };
            target.DrawRectangle(&outer, brush, 1.3, None);
            if is_focus {
                let inner = D2D_RECT_F {
                    left: cx - 2.5,
                    top: cy - 2.0,
                    right: cx + 2.5,
                    bottom: cy + 2.0,
                };
                target.FillRectangle(&inner, brush);
            }
        }
        HudButton::Pause => {
            if paused {
                // Play triangle approximation with crisp strokes.
                target.DrawLine(pt(-2.5, -4.5), pt(4.0, 0.0), brush, 1.6, None);
                target.DrawLine(pt(4.0, 0.0), pt(-2.5, 4.5), brush, 1.6, None);
                target.DrawLine(pt(-2.5, 4.5), pt(-2.5, -4.5), brush, 1.6, None);
            } else {
                target.FillRectangle(
                    &D2D_RECT_F {
                        left: cx - 4.0,
                        top: cy - 4.5,
                        right: cx - 1.5,
                        bottom: cy + 4.5,
                    },
                    brush,
                );
                target.FillRectangle(
                    &D2D_RECT_F {
                        left: cx + 1.5,
                        top: cy - 4.5,
                        right: cx + 4.0,
                        bottom: cy + 4.5,
                    },
                    brush,
                );
            }
        }
        HudButton::Snap => {
            let body = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 6.0,
                    top: cy - 3.5,
                    right: cx + 6.0,
                    bottom: cy + 5.0,
                },
                radiusX: 1.5,
                radiusY: 1.5,
            };
            target.DrawRoundedRectangle(&body, brush, 1.35, None);
            target.DrawLine(pt(-2.5, -3.5), pt(-1.5, -5.5), brush, 1.3, None);
            target.DrawLine(pt(-1.5, -5.5), pt(1.5, -5.5), brush, 1.3, None);
            target.DrawLine(pt(1.5, -5.5), pt(2.5, -3.5), brush, 1.3, None);
            target.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: pt(0.0, 0.8),
                    radiusX: 2.3,
                    radiusY: 2.3,
                },
                brush,
                1.35,
                None,
            );
        }
        HudButton::Finish => {
            target.DrawLine(pt(-5.0, 0.2), pt(-1.4, 4.0), brush, 1.9, None);
            target.DrawLine(pt(-1.4, 4.0), pt(5.5, -4.0), brush, 1.9, None);
        }
        HudButton::Cancel => {
            target.DrawLine(pt(-4.2, -4.2), pt(4.2, 4.2), brush, 1.6, None);
            target.DrawLine(pt(4.2, -4.2), pt(-4.2, 4.2), brush, 1.6, None);
        }
    }
}

/// Draw compact amber shield icon when a click is blocked by the password / protected-window guard.
pub(super) unsafe fn draw_shield(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
) {
    brush.SetColor(&color);
    let pt = |dx: f32, dy: f32| D2D_POINT_2F {
        x: cx + dx,
        y: cy + dy,
    };
    target.DrawLine(pt(0.0, -6.0), pt(5.0, -4.0), brush, 1.5, None);
    target.DrawLine(pt(5.0, -4.0), pt(4.2, 2.0), brush, 1.5, None);
    target.DrawLine(pt(4.2, 2.0), pt(0.0, 6.0), brush, 1.5, None);
    target.DrawLine(pt(0.0, 6.0), pt(-4.2, 2.0), brush, 1.5, None);
    target.DrawLine(pt(-4.2, 2.0), pt(-5.0, -4.0), brush, 1.5, None);
    target.DrawLine(pt(-5.0, -4.0), pt(0.0, -6.0), brush, 1.5, None);
    target.DrawLine(pt(0.0, -2.5), pt(0.0, 1.2), brush, 1.5, None);
    target.FillEllipse(
        &D2D1_ELLIPSE {
            point: pt(0.0, 3.2),
            radiusX: 0.9,
            radiusY: 0.9,
        },
        brush,
    );
}
