//! Only the tip and document identity survive pointer-down. Release starts the
//! existing boxed DirectWrite EDIT; cancellation adds no undo item.
use super::*;
use crate::{desktop, editor::DocumentStamp, stroke_style::Color, viewport::Viewport};
use windows::Win32::{
    Graphics::Direct2D::{Common::*, *},
    UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
};
pub(in crate::desktop) struct Drag {
    tip: Point,
    stamp: DocumentStamp,
}
/// Keep the target exposed. A click supplies no direction; a leftward drag
/// places the box to the left of the release point rather than over the tip.
fn box_anchor(
    tip: Point,
    release: Point,
    width: f32,
    image_width: u32,
    image_height: u32,
) -> Point {
    let gap = 16.;
    let right = image_width as f32;
    let mut anchor = release;
    if release.x < tip.x {
        anchor.x = (release.x - width).max(0.);
    }
    if anchor.x <= tip.x && tip.x <= anchor.x + width && anchor.y <= tip.y {
        if tip.x + gap + width <= right {
            anchor.x = tip.x + gap;
        } else if tip.x >= width + gap {
            anchor.x = tip.x - width - gap;
        } else if tip.y + gap < image_height as f32 {
            anchor.y = tip.y + gap;
        } else {
            // Constrained small image: retain a visible tip and allow the box
            // to extend past the nearest edge instead of covering its target.
            anchor.x = if tip.x >= right / 2. {
                tip.x - gap - width
            } else {
                tip.x + gap
            };
        }
    }
    anchor
}
pub(in crate::desktop) unsafe fn dispatch(hwnd: HWND, s: &State, msg: u32, lp: LPARAM) -> bool {
    if !matches!(
        msg,
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS
    ) {
        return false;
    }
    if msg == WM_LBUTTONDOWN {
        {
            let c = s.canvas.borrow();
            if c.tool != Tool::Text || !c.tool_profiles.callout {
                return false;
            }
        }
        let screen = desktop::procedure::logical_point(hwnd, lp);
        if !desktop::display_edit::prepare_text_at(s, screen) {
            return true;
        }
        {
            let mut c = s.canvas.borrow_mut();
            if let Some(tip) = c.image_point(screen, false) {
                c.callout_drag = Some(Drag {
                    tip,
                    stamp: c.editor.document_stamp(),
                });
            } else {
                return true;
            }
        }
        SetCapture(hwnd);
        if GetCapture() != hwnd {
            s.canvas.borrow_mut().callout_drag = None;
        }
        return true;
    }
    let Ok(mut c) = s.canvas.try_borrow_mut() else {
        return false;
    };
    let drag = c.callout_drag.take();
    drop(c);
    let Some(drag) = drag else { return false };
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if msg != WM_LBUTTONUP {
        return false;
    }
    let pending = {
        let c = s.canvas.borrow();
        if !drag.stamp.matches(&c.editor) || c.tool != Tool::Text || !c.tool_profiles.callout {
            return true;
        }
        let Some(point) = c.image_point(desktop::procedure::logical_point(hwnd, lp), false) else {
            return true;
        };
        let Some(image) = &c.image else { return true };
        let Some(b) = c.tool_profiles.text_box else {
            return true;
        };
        let mut style = c.editor.style();
        if style.fill().is_none() {
            let Color(r, g, b) = style.color();
            let fill = if u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 128000 {
                Color(24, 24, 24)
            } else {
                Color(250, 250, 250)
            };
            style = style.with_fill(Some(fill));
        }
        if style.corner_radius() == 0. {
            style = style.with_corner_radius(6.).unwrap();
        }
        Pending {
            tip: Some(drag.tip),
            point: box_anchor(drag.tip, point, b.width(), image.width, image.height),
            stamp: drag.stamp,
            index: None,
            pixels: image.pixels.clone(),
            text: None,
            geometry: Some(b),
            tool: Tool::Text,
            font: c.tool_profiles.text_font.clone(),
            style,
        }
    };
    run(hwnd, s, pending);
    true
}
pub(in crate::desktop) unsafe fn tail(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    s: &crate::editor::Stroke,
    v: Viewport,
) -> windows::core::Result<()> {
    let Some(points) = s.callout_triangle() else {
        return Ok(());
    };
    let [a, b, c] = points.map(|p| D2D_POINT_2F {
        x: v.origin.x + p.x * v.scale,
        y: v.origin.y + p.y * v.scale,
    });
    let path = target.GetFactory()?.CreatePathGeometry()?;
    let sink = path.Open()?;
    sink.BeginFigure(a, D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLines(&[b, c]);
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    sink.Close()?;
    target.FillGeometry(&path, brush, None);
    Ok(())
}
