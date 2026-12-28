//! Project document points without changing them. Keep one pen and point buffer
//! per guide stream, and let GDI join the complete path inside the paint clip.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct View {
    rect: RECT,
    sx: f64,
    sy: f64,
}

impl View {
    pub(super) fn new((w, h): (u32, u32), rect: RECT) -> Self {
        Self {
            rect,
            sx: f64::from(rect.right - rect.left) / f64::from(w),
            sy: f64::from(rect.bottom - rect.top) / f64::from(h),
        }
    }

    fn map(self, (x, y): Coord) -> POINT {
        POINT {
            x: self.rect.left + (f64::from(x) * self.sx).round() as i32,
            y: self.rect.top + (f64::from(y) * self.sy).round() as i32,
        }
    }

    fn width(self, radius: u32) -> i32 {
        ((2.0 * f64::from(radius) * self.sx).round() as i32).clamp(2, 1024)
    }
}

/// Ink changes at the old cap and new segment. For lassos include both the
/// old and new closing edges. Moving/resizing boxes replace all four edges.
pub(super) fn damage(panel: &Panel, rect: RECT, path: &[Coord], next: Coord) -> Option<RECT> {
    let view = View::new(panel.size, rect);
    let a = view.map(*path.last()?);
    let b = view.map(next);
    let (c, radius) = match panel.tool {
        LASSO => (view.map(path[0]), 0),
        BRUSH | ERASE | MASK => (a, panel.radius),
        _ => return None,
    };
    // Include rounded joins, the single-point one-pixel tail and rounding.
    let pad = (view.width(radius) + 1) / 2 + 2;
    Some(RECT {
        left: a.x.min(b.x).min(c.x) - pad,
        top: a.y.min(b.y).min(c.y) - pad,
        right: a.x.max(b.x).max(c.x) + pad + 1,
        bottom: a.y.max(b.y).max(c.y) + pad + 1,
    })
}

struct Pen {
    handle: HPEN,
    width: i32,
    rgb: u32,
}

impl Drop for Pen {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.handle.into());
        }
    }
}

#[derive(Default)]
pub(super) struct Stroke {
    rect: RECT,
    points: Vec<POINT>,
    pen: Option<Pen>,
    #[cfg(test)]
    pub(super) mapped: usize,
    #[cfg(test)]
    pub(super) pens: usize,
}

impl Stroke {
    pub(super) fn reset(&mut self) {
        self.points.clear();
    }

    unsafe fn draw(
        &mut self,
        dc: HDC,
        view: View,
        path: &[Coord],
        radius: u32,
        rgb: u32,
        close: bool,
    ) -> bool {
        if path.is_empty() {
            return true;
        }
        let width = view.width(radius);
        if self
            .pen
            .as_ref()
            .is_none_or(|p| p.width != width || p.rgb != rgb)
        {
            let handle = CreatePen(PS_SOLID, width, modal_shell::bgr(rgb));
            if handle.is_invalid() {
                return false;
            }
            self.pen = Some(Pen { handle, width, rgb });
            #[cfg(test)]
            {
                self.pens += 1;
            }
        }
        if self.rect != view.rect {
            self.rect = view.rect;
            self.reset();
        }
        // Gesture replacement clears the prefix. Only an in-flight freehand
        // path can retain points across calls, and it is strictly append-only.
        let new = &path[self.points.len()..];
        self.points.extend(new.iter().copied().map(|p| view.map(p)));
        #[cfg(test)]
        {
            self.mapped += new.len();
        }
        if close {
            self.points.push(self.points[0]);
        } else if path.len() == 1 {
            let mut end = self.points[0];
            end.x += 1;
            self.points.push(end);
        }
        let old = SelectObject(dc, self.pen.as_ref().unwrap().handle.into());
        let mut ok = !old.is_invalid();
        if ok {
            ok = Polyline(dc, &self.points).as_bool();
            ok &= !SelectObject(dc, old).is_invalid();
        }
        self.points.truncate(path.len());
        ok
    }

    unsafe fn edge(&mut self, dc: HDC, view: View, (x, y): Coord, (u, v): Coord, rgb: u32) -> bool {
        self.reset();
        self.draw(dc, view, &[(x, y), (u, y), (u, v), (x, v)], 0, rgb, true)
    }

    pub(super) unsafe fn selection(
        &mut self,
        dc: HDC,
        view: View,
        selection: Option<&Selection>,
        accent: u32,
        first: usize,
    ) -> Option<usize> {
        let Some(selection) = selection else {
            return Some(0);
        };
        match selection {
            Selection::Paint(strokes) => {
                let mut ok = true;
                for (radius, path) in strokes.get(first..)? {
                    self.reset();
                    ok &= self.draw(dc, view, path, *radius, accent, false);
                }
                ok.then_some(strokes.len())
            }
            _ if first == 1 => Some(1),
            Selection::Box {
                x,
                y,
                width,
                height,
            } => self
                .edge(
                    dc,
                    view,
                    (*x as i32, *y as i32),
                    ((x + width) as i32 - 1, (y + height) as i32 - 1),
                    accent,
                )
                .then_some(1),
            Selection::Lasso(path) => {
                self.reset();
                self.draw(dc, view, path, 0, accent, true).then_some(1)
            }
        }
    }

    pub(super) unsafe fn drag(&mut self, dc: HDC, view: View, dialog: &Dialog, accent: u32) {
        let Some(Drag::Canvas(path)) = &dialog.drag else {
            return;
        };
        let panel = &dialog.panel;
        let a = path[0];
        let b = path[path.len() - 1];
        match panel.tool {
            MOVE => {
                let layer = dialog.active;
                let x = layer.offset.0 + b.0 - a.0;
                let y = layer.offset.1 + b.1 - a.1;
                self.edge(
                    dc,
                    view,
                    (x, y),
                    (x + layer.size.0 as i32 - 1, y + layer.size.1 as i32 - 1),
                    neuro_mini_ui::theme::Feedback::Info
                        .ink(crate::desktop::strip_theme::current()),
                );
            }
            BOX => {
                self.edge(dc, view, a, b, accent);
            }
            LASSO => {
                self.draw(dc, view, path, 0, accent, true);
            }
            tool => {
                let rgb = match tool {
                    BRUSH => panel.rgb,
                    ERASE => crate::desktop::strip_theme::current().colors().dim,
                    _ => accent,
                };
                self.draw(dc, view, path, panel.radius, rgb, false);
            }
        }
    }
}
