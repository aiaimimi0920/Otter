//! One captured gesture places the box and points its leader; only text commit edits the document.
use super::*;
use crate::{desktop, editor::DocumentStamp, stroke_style::Color, viewport::Viewport};
use windows::Win32::{
    Graphics::Direct2D::{Common::*, *},
    UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
};
pub(in crate::desktop) struct Drag {
    anchor: Point,
    tip: Point,
    threshold: f32,
    extended: bool,
    stamp: DocumentStamp,
    preview: crate::editor::Stroke,
    path: Option<Vec<Point>>,
}
impl Drag {
    pub(in crate::desktop) unsafe fn paint(
        &self,
        t: &ID2D1RenderTarget,
        b: &ID2D1SolidColorBrush,
        v: Viewport,
        cache: &mut desktop::effect_cache::annotation_cache::Cache,
    ) {
        let prev = b.GetColor();
        let Color(r, g, blue) = self.preview.color;
        b.SetColor(&D2D1_COLOR_F {
            r: r as f32 / 255.,
            g: g as f32 / 255.,
            b: blue as f32 / 255.,
            a: self.preview.paint_alpha.stroke(),
        });
        let _ = desktop::annotation_text::draw_cached(t, b, &self.preview, v, false, cache);
        b.SetColor(&prev);
    }
    fn update(&mut self, p: Point) {
        if self.tip == p {
            return;
        }
        if let Some(path) = self.path.as_mut() {
            if self.tip != self.anchor || self.extended || !path.is_empty() {
                if path.len() == 128 {
                    // Keep the document's 128-waypoint contract. Discard the
                    // least detour, not every second point: a sharp reversal
                    // matters even when its neighbours coincide.
                    let remove = (0..path.len())
                        .min_by(|&i, &j| {
                            let cost = |k: usize| {
                                let a = if k == 0 { self.anchor } else { path[k - 1] };
                                let b = path[k];
                                let c = path.get(k + 1).copied().unwrap_or(self.tip);
                                let length = |p: Point, q: Point| (p.x - q.x).hypot(p.y - q.y);
                                length(a, b) + length(b, c) - length(a, c)
                            };
                            cost(i).total_cmp(&cost(j))
                        })
                        .unwrap();
                    path.remove(remove);
                }
                path.push(self.tip);
            }
        }
        self.tip = p;
        // Four display DIPs from the press, latched: a return to the box
        // after a real excursion must not demote the gesture to a click.
        self.extended |= (p.x - self.anchor.x).hypot(p.y - self.anchor.y) >= self.threshold;
        if !self.extended {
            return;
        }
        if let Some(text) = self.preview.text.take() {
            self.preview.text = text
                .with_callout(p)
                .and_then(|t| t.with_curve(self.path.as_deref().unwrap_or_default()));
        }
    }
}
unsafe fn leader(
    t: &ID2D1RenderTarget,
    b: &ID2D1SolidColorBrush,
    edge: D2D_POINT_2F,
    tip: D2D_POINT_2F,
    weight: f32,
    scale: f32,
) {
    let (dx, dy) = (tip.x - edge.x, tip.y - edge.y);
    let length = dx.hypot(dy);
    if length <= f32::EPSILON {
        return;
    }
    t.DrawLine(edge, tip, b, weight, None);
    // Sample spacing describes the tangent, not the size of the arrowhead.
    let k = 7. * scale / length;
    for side in [-0.5, 0.5] {
        let wing = D2D_POINT_2F {
            x: tip.x - k * (dx - side * dy),
            y: tip.y - k * (dy + side * dx),
        };
        t.DrawLine(tip, wing, b, weight, None);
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
                let font = &c.tool_profiles.text_font;
                let Some(text) = TextAnnotation::new(
                    crate::ui_text::text("edit-callout-placeholder"),
                    font.family(),
                    font.font_size(),
                    font.bold(),
                )
                .map(|t| t.with_geometry(c.tool_profiles.text_box)) else {
                    return true;
                };
                let Ok(size) = desktop::annotation_text::measure(&text) else {
                    return true;
                };
                let Ok(preview) = crate::editor::Stroke::preview_text(
                    tip,
                    size,
                    text,
                    box_style(c.editor.style()),
                ) else {
                    return true;
                };
                c.callout_drag = Some(Drag {
                    anchor: tip,
                    threshold: 4.0 / c.viewport.scale,
                    extended: false,
                    tip,
                    stamp: c.editor.document_stamp(),
                    preview,
                    path: c.tool_profiles.curved_callout.then(Vec::new),
                });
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
        let p = c.image_point(desktop::procedure::logical_point(hwnd, lp), true);
        if let Some(d) = c.callout_drag.as_mut() {
            if let Some(p) = p {
                d.update(p);
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
            }
            return true;
        }
        return false;
    }
    let drag = c.callout_drag.take();
    drop(c);
    let Some(mut drag) = drag else { return false };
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
        let Some(point) = c.image_point(desktop::procedure::logical_point(hwnd, lp), true) else {
            return true;
        };
        let Some(image) = &c.image else { return true };
        let Some(b) = c.tool_profiles.text_box else {
            return true;
        };
        drag.update(point);
        Pending {
            curve: if drag.extended {
                drag.path.unwrap_or_default()
            } else {
                Vec::new()
            },
            tip: drag.extended.then_some(point),
            point: drag.anchor,
            stamp: drag.stamp,
            index: None,
            pixels: image.pixels.clone(),
            text: None,
            geometry: Some(b),
            tool: Tool::Text,
            font: c.tool_profiles.text_font.clone(),
            style: drag.preview.style(),
        }
    };
    run(hwnd, s, pending);
    true
}
fn box_style(mut style: crate::stroke_style::StrokeStyle) -> crate::stroke_style::StrokeStyle {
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
    style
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
    let [a_box, b_box] = s.points.as_slice() else {
        return Ok(());
    };
    let hx = (b_box.x - a_box.x).abs() * 0.5;
    let hy = (b_box.y - a_box.y).abs() * 0.5;
    let [a, b, c] = points.map(|p| D2D_POINT_2F {
        x: v.origin.x + p.x * v.scale,
        y: v.origin.y + p.y * v.scale,
    });
    let mut edge = D2D_POINT_2F {
        x: (a.x + c.x) * 0.5,
        y: (a.y + c.y) * 0.5,
    };
    let center = crate::rotation::center(&s.points);
    let mut exited = false;
    let mut previous = edge;
    for &p in s.text.as_ref().unwrap().curve() {
        let local = crate::rotation::rotate(p, center, -s.rotation);
        if !exited && (local.x - center.x).abs() <= hx && (local.y - center.y).abs() <= hy {
            continue;
        }
        exited = true;
        let to = D2D_POINT_2F {
            x: v.origin.x + local.x * v.scale,
            y: v.origin.y + local.y * v.scale,
        };
        target.DrawLine(edge, to, brush, 2. * v.scale, None);
        // A saved path may already contain the release point. Retain the
        // incoming tangent rather than passing a zero-length segment to leader.
        if (to.x - edge.x).hypot(to.y - edge.y) > f32::EPSILON {
            previous = edge;
        }
        edge = to;
    }
    if (edge.x - b.x).hypot(edge.y - b.y) <= f32::EPSILON {
        edge = previous;
    }
    leader(target, brush, edge, b, 2. * v.scale, v.scale);
    Ok(())
}
