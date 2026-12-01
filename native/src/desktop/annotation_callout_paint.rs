//! Place a box, then drag its leader. Neither preview nor cancellation edits the document.
use super::*;
use crate::{desktop, editor::DocumentStamp, stroke_style::Color, viewport::Viewport};
use windows::Win32::{
    Graphics::Direct2D::{Common::*, *},
    UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
};
pub(in crate::desktop) struct Drag {
    anchor: Point,
    tip: Point,
    stamp: DocumentStamp,
    ready: bool,
    tracking: bool,
}
impl Drag {
    pub(in crate::desktop) unsafe fn paint(
        &self,
        t: &ID2D1RenderTarget,
        b: &ID2D1SolidColorBrush,
        v: Viewport,
        width: f32,
    ) {
        let p = |s: Point| D2D_POINT_2F {
            x: v.origin.x + s.x * v.scale,
            y: v.origin.y + s.y * v.scale,
        };
        let a = p(self.anchor);
        let color = b.GetColor();
        for (shade, weight) in [(0., 3.), (1., 1.)] {
            b.SetColor(&D2D1_COLOR_F {
                r: shade,
                g: shade,
                b: shade,
                a: 1.,
            });
            t.DrawRectangle(
                &D2D_RECT_F {
                    left: a.x,
                    top: a.y,
                    right: a.x + width * v.scale,
                    bottom: a.y + 20. * v.scale,
                },
                b,
                weight,
                None,
            );
            if self.tracking {
                t.DrawLine(a, p(self.tip), b, weight, None);
            }
        }
        b.SetColor(&color);
    }
}
pub(in crate::desktop) unsafe fn dispatch(
    hwnd: HWND,
    s: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> bool {
    let esc = msg == WM_KEYDOWN && wp.0 == 27;
    if !matches!(
        msg,
        WM_LBUTTONDOWN
            | WM_MOUSEMOVE
            | WM_LBUTTONUP
            | WM_CAPTURECHANGED
            | WM_CANCELMODE
            | WM_KILLFOCUS
    ) && !esc
    {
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
        if s.canvas.borrow().callout_drag.is_none()
            && !desktop::display_edit::prepare_text_at(s, screen)
        {
            return true;
        }
        {
            let mut c = s.canvas.borrow_mut();
            if let Some(tip) = c.image_point(screen, false) {
                if let Some(d) = &mut c.callout_drag {
                    if d.ready {
                        d.tracking = true;
                        d.tip = tip;
                    }
                } else {
                    c.callout_drag = Some(Drag {
                        anchor: tip,
                        tip,
                        stamp: c.editor.document_stamp(),
                        ready: false,
                        tracking: false,
                    });
                }
            } else {
                return true;
            }
        }
        SetCapture(hwnd);
        if GetCapture() != hwnd {
            s.canvas.borrow_mut().callout_drag = None;
        }
        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
        return true;
    }
    let Ok(mut c) = s.canvas.try_borrow_mut() else {
        return false;
    };
    if c.callout_drag.is_none() {
        return false;
    }
    if msg == WM_MOUSEMOVE {
        let p = c.image_point(desktop::procedure::logical_point(hwnd, lp), false);
        if let Some(d) = c.callout_drag.as_mut() {
            if d.tracking {
                if let Some(p) = p {
                    d.tip = p;
                }
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
            }
            return true;
        }
        return false;
    }
    if msg == WM_LBUTTONUP && c.callout_drag.as_ref().is_some_and(|d| !d.ready) {
        c.callout_drag.as_mut().unwrap().ready = true;
        drop(c);
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        return true;
    }
    if msg == WM_CAPTURECHANGED
        && lp.0 == 0
        && c.callout_drag
            .as_ref()
            .is_some_and(|d| d.ready && !d.tracking)
    {
        return true;
    }
    let drag = c.callout_drag.take();
    drop(c);
    let Some(drag) = drag else { return false };
    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if msg != WM_LBUTTONUP {
        return esc;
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
            tip: Some(point),
            point: drag.anchor,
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
    let edge = D2D_POINT_2F {
        x: (a.x + c.x) * 0.5,
        y: (a.y + c.y) * 0.5,
    };
    target.DrawLine(edge, b, brush, 2. * v.scale, None);
    Ok(())
}
