//! Crisp Direct2D vector glyphs for the 5 pure-icon Scheme B top-bar toggles (`24×24 DIP`)
//! and the dynamic primary trigger pill (`➤` / `✓`) on the Alt+E Bottom AI Panel.
use super::super::panel_layout::{PrimarySlot, ToggleKind};
use crate::desktop::button_visual_scheme::d2d_color;
use windows::Win32::{
    Foundation::RECT,
    Graphics::{Direct2D::Common::*, Direct2D::*},
};

// Keep the icon cutout in sync with the shared segment face.
fn toggle_cell_bg(active: bool, hot: bool) -> u32 {
    {
        crate::desktop::chrome_skin::face(
            neuro_mini_ui::theme::Face::Segment { selected: active },
            true,
            hot,
            false,
            false,
        )
        .fill
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw_toggle_icon(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    kind: ToggleKind,
    rc: RECT,
    color: u32,
    active: bool,
    hot: bool,
    s: f32,
) {
    brush.SetColor(&d2d_color(color, 1.0));
    let cx = (rc.left + rc.right) as f32 * 0.5 - 0.8 * s;
    let cy = (rc.top + rc.bottom) as f32 * 0.5 + 0.5 * s;
    let sw = 1.3 * s;
    match kind {
        ToggleKind::AutoHint => {
            let r_long = 4.7 * s;
            let r_short = 1.65 * s;
            let pts = [
                (cx, cy - r_long),
                (cx + r_short, cy - r_short),
                (cx + r_long, cy),
                (cx + r_short, cy + r_short),
                (cx, cy + r_long),
                (cx - r_short, cy + r_short),
                (cx - r_long, cy),
                (cx - r_short, cy - r_short),
            ];
            for i in 0..pts.len() {
                let (x0, y0) = pts[i];
                let (x1, y1) = pts[(i + 1) % pts.len()];
                rt.DrawLine(
                    D2D_POINT_2F { x: x0, y: y0 },
                    D2D_POINT_2F { x: x1, y: y1 },
                    brush,
                    sw,
                    None,
                );
            }
        }
        ToggleKind::EditorOnPin => {
            let back = D2D_RECT_F {
                left: cx - 4.5 * s,
                top: cy - 4.2 * s,
                right: cx + 2.2 * s,
                bottom: cy + 2.4 * s,
            };
            rt.DrawRectangle(&back, brush, 1.1 * s, None);
            let front = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 1.2 * s,
                    top: cy - 0.5 * s,
                    right: cx + 4.8 * s,
                    bottom: cy + 4.3 * s,
                },
                radiusX: 1.5 * s,
                radiusY: 1.5 * s,
            };
            brush.SetColor(&d2d_color(toggle_cell_bg(active, hot), 1.0));
            rt.FillRoundedRectangle(&front, brush);
            brush.SetColor(&d2d_color(color, 1.0));
            rt.DrawRoundedRectangle(&front, brush, 1.2 * s, None);
        }
        ToggleKind::FlowPolish => {
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 4.2 * s,
                    y: cy + 4.2 * s,
                },
                D2D_POINT_2F {
                    x: cx + 1.8 * s,
                    y: cy - 1.8 * s,
                },
                brush,
                1.5 * s,
                None,
            );
            let sx = cx + 2.9 * s;
            let sy = cy - 2.9 * s;
            rt.DrawLine(
                D2D_POINT_2F {
                    x: sx - 1.9 * s,
                    y: sy,
                },
                D2D_POINT_2F {
                    x: sx + 1.9 * s,
                    y: sy,
                },
                brush,
                1.15 * s,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F {
                    x: sx,
                    y: sy - 1.9 * s,
                },
                D2D_POINT_2F {
                    x: sx,
                    y: sy + 1.9 * s,
                },
                brush,
                1.15 * s,
                None,
            );
        }
        ToggleKind::BatchMode => {
            for dy in [-3.1, 0.0, 3.1] {
                let y = cy + dy * s;
                rt.DrawLine(
                    D2D_POINT_2F { x: cx - 4.3 * s, y },
                    D2D_POINT_2F { x: cx + 4.3 * s, y },
                    brush,
                    1.35 * s,
                    None,
                );
            }
        }
        ToggleKind::ExtraExpand => {
            let box_rc = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 4.5 * s,
                    top: cy - 3.8 * s,
                    right: cx + 4.5 * s,
                    bottom: cy + 3.8 * s,
                },
                radiusX: 1.3 * s,
                radiusY: 1.3 * s,
            };
            rt.DrawRoundedRectangle(&box_rc, brush, 1.2 * s, None);
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx,
                    y: cy - 3.6 * s,
                },
                D2D_POINT_2F {
                    x: cx,
                    y: cy + 3.6 * s,
                },
                brush,
                1.2 * s,
                None,
            );
        }
    }
}

pub(super) unsafe fn draw_primary_icon(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    slot: PrimarySlot,
    rc: RECT,
    color: u32,
    s: f32,
) {
    brush.SetColor(&d2d_color(color, 1.0));
    let cx = (rc.left + rc.right) as f32 * 0.5;
    let cy = (rc.top + rc.bottom) as f32 * 0.5 - 0.3 * s;
    match slot {
        PrimarySlot::ApplyAll => {
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 4.2 * s,
                    y: cy + 0.3 * s,
                },
                D2D_POINT_2F {
                    x: cx - 1.0 * s,
                    y: cy + 3.5 * s,
                },
                brush,
                1.75 * s,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 1.0 * s,
                    y: cy + 3.5 * s,
                },
                D2D_POINT_2F {
                    x: cx + 4.5 * s,
                    y: cy - 3.1 * s,
                },
                brush,
                1.75 * s,
                None,
            );
        }
        PrimarySlot::SendAll { .. } => {
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx - 4.3 * s,
                    y: cy,
                },
                D2D_POINT_2F {
                    x: cx + 4.2 * s,
                    y: cy,
                },
                brush,
                1.65 * s,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + 0.5 * s,
                    y: cy - 3.5 * s,
                },
                D2D_POINT_2F {
                    x: cx + 4.3 * s,
                    y: cy,
                },
                brush,
                1.65 * s,
                None,
            );
            rt.DrawLine(
                D2D_POINT_2F {
                    x: cx + 0.5 * s,
                    y: cy + 3.5 * s,
                },
                D2D_POINT_2F {
                    x: cx + 4.3 * s,
                    y: cy,
                },
                brush,
                1.65 * s,
                None,
            );
        }
        PrimarySlot::Hidden => {}
    }
}
