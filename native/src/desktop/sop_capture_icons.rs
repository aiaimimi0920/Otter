//! Direct2D `16x16` DIP icons for Tutorial Capture.
use windows::Win32::Graphics::Direct2D::{Common::*, *};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HudButton {
    Scope,
    CropMode,
    AutoMask,
    Pause,
    Snap,
    Finish,
    Cancel,
}

/// One set of crop marks for the recording strip and the step being reviewed.
pub(super) unsafe fn crop_icon(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    focused: bool,
) {
    let point = |x, y| D2D_POINT_2F {
        x: cx + x,
        y: cy + y,
    };
    for dx in [-1., 1.] {
        for dy in [-1., 1.] {
            let corner = point(6. * dx, 5. * dy);
            target.DrawLine(corner, point(2.5 * dx, 5. * dy), brush, 1.5, None);
            target.DrawLine(corner, point(6. * dx, 1.5 * dy), brush, 1.5, None);
        }
    }
    if focused {
        target.FillRectangle(
            &D2D_RECT_F {
                left: cx - 3.,
                top: cy - 2.,
                right: cx + 3.,
                bottom: cy + 2.,
            },
            brush,
        );
    }
}

impl HudButton {
    pub(super) const ALL: [Self; 7] = [
        Self::Scope,
        Self::CropMode,
        Self::AutoMask,
        Self::Pause,
        Self::Snap,
        Self::Finish,
        Self::Cancel,
    ];

    pub(super) fn label_key(self, is_window: bool, is_focus: bool, paused: bool) -> &'static str {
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
            Self::AutoMask => "sop-hud-auto",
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
    auto_mask: bool,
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
                crop_icon(target, brush, cx, cy, false);
            }
        }
        HudButton::AutoMask => {
            let track = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 8.,
                    top: cy - 4.5,
                    right: cx + 8.,
                    bottom: cy + 4.5,
                },
                radiusX: 4.5,
                radiusY: 4.5,
            };
            target.DrawRoundedRectangle(&track, brush, 1.3, None);
            target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(if auto_mask { 3.5 } else { -3.5 }, 0.),
                    radiusX: 2.6,
                    radiusY: 2.6,
                },
                brush,
            );
        }
        HudButton::CropMode => crop_icon(target, brush, cx, cy, is_focus),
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
