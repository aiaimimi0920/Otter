//! Fixed action strip, intentionally outside the clipped and scrolled scene.
use super::{icons::d2d_color, layout::Action, skin, HitPart, Layout, Snapshot};
use windows::Win32::Graphics::Direct2D::{Common::*, *};

pub(super) unsafe fn draw(
    rt: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    layout: &Layout,
    snap: &Snapshot,
    scale: f32,
) {
    let y = layout.tree.bottom as f32 + scale * 0.5;
    brush.SetColor(&d2d_color(skin::line(), 1.));
    rt.DrawLine(
        D2D_POINT_2F {
            x: layout.tree.left as f32,
            y,
        },
        D2D_POINT_2F {
            x: layout.tree.right as f32,
            y,
        },
        brush,
        scale,
        None,
    );
    for action in Action::ALL {
        let i = action as usize;
        let rect = layout.buttons[i];
        if (rect.bottom - rect.top).min(rect.right - rect.left) < (16. * scale) as i32 {
            continue;
        }
        let hot = snap.hover == Some(HitPart::Button(action));
        let pressed = hot && snap.pressed == Some(action);
        let enabled = snap.enabled[i];
        let interaction = skin::interaction(enabled, hot, pressed);
        let role = if action == Action::Delete && hot {
            skin::Command::Destructive
        } else {
            skin::Command::Standard
        };
        let style = skin::command(role, interaction, false);
        let face = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.left as f32 + 0.5 * scale,
                top: rect.top as f32 + 0.5 * scale,
                right: rect.right as f32 - 0.5 * scale,
                bottom: rect.bottom as f32 - 0.5 * scale,
            },
            radiusX: 4. * scale,
            radiusY: 4. * scale,
        };
        brush.SetColor(&d2d_color(style.fill, 1.));
        rt.FillRoundedRectangle(&face, brush);
        brush.SetColor(&d2d_color(style.edge, 1.));
        rt.DrawRoundedRectangle(&face, brush, scale, None);
        let ink = if action == Action::Delete && enabled {
            skin::danger()
        } else {
            style.ink
        };
        brush.SetColor(&d2d_color(ink, 1.));
        let cx = (rect.left + rect.right) as f32 / 2.;
        let cy = (rect.top + rect.bottom) as f32 / 2.;
        let p = |x: f32, y: f32| D2D_POINT_2F {
            x: cx + x * scale,
            y: cy + y * scale,
        };
        let line = |x1, y1, x2, y2| rt.DrawLine(p(x1, y1), p(x2, y2), brush, 1.45 * scale, None);
        match action {
            Action::New => {
                line(-6., 0., 6., 0.);
                line(0., -6., 0., 6.);
            }
            Action::Merge => {
                for dir in [-1.0_f32, 1.] {
                    line(5. * dir, -6., 5. * dir, -2.);
                    line(5. * dir, -2., 0., 1.);
                    line(4. * dir, 2., 0., 6.);
                }
                line(0., 1., 0., 6.);
            }
            Action::Delete => {
                line(-6., -4., 6., -4.);
                line(-2.5, -6.5, 2.5, -6.5);
                line(-4., 6., 4., 6.);
                for dir in [-1.0_f32, 1.] {
                    line(4.5 * dir, -4., 4. * dir, 6.);
                    line(1.5 * dir, -2., 1.5 * dir, 4.);
                }
            }
        }
    }
}
