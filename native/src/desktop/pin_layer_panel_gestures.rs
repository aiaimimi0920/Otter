//! Capture spans exactly one gesture. No edits or transfers on capture loss;
//! the final pointer position and Ctrl state come from the release message.
use super::*;
use commands::{redraw, tip};
use windows::Win32::System::SystemServices::MK_CONTROL;

unsafe fn local(h: HWND, id: u16, mut screen: POINT) -> Option<(HWND, RECT, POINT)> {
    let child = GetDlgItem(Some(h), id.into()).ok()?;
    let mut r = RECT::default();
    GetClientRect(child, &mut r).ok()?;
    ScreenToClient(child, &mut screen)
        .as_bool()
        .then_some((child, r, screen))
}

pub(super) fn row_index(r: RECT, pt: POINT) -> Option<usize> {
    if pt.x < r.left || pt.x >= r.right || pt.y < r.top || pt.y >= r.bottom {
        return None;
    }
    Some(((pt.y - r.top + 1) as usize * ROWS - 1) / (r.bottom - r.top) as usize)
}

unsafe fn row_at(h: HWND, screen: POINT) -> Option<usize> {
    let (_, rc, pt) = local(h, LIST, screen)?;
    row_index(rc, pt)
}

unsafe fn target(h: HWND, point: POINT, copy: bool) -> Option<&'static str> {
    let mut rect = RECT::default();
    GetWindowRect(h, &mut rect).ok()?;
    if PtInRect(&rect, point).as_bool()
        || MonitorFromPoint(point, MONITOR_DEFAULTTONULL).is_invalid()
    {
        return None;
    }
    let owner = GetWindow(h, GW_OWNER).ok()?;
    let hit = GetAncestor(WindowFromPoint(point), GA_ROOT);
    if hit == owner || hit == h {
        return None;
    }
    // This is only a hint. The application resolves the precise pin again
    // after the owner has been re-enabled and all modal windows are gone.
    let mut pid = 0;
    if !hit.is_invalid() {
        GetWindowThreadProcessId(hit, Some(&mut pid));
    }
    if pid == std::process::id() {
        let mut class = [0; 128];
        let mut other = [0; 128];
        if GetClassNameW(owner, &mut class) <= 0
            || GetClassNameW(hit, &mut other) <= 0
            || class != other
        {
            return None;
        }
        return Some(if copy {
            "pin-layers-copy-pin"
        } else {
            "pin-layers-move-pin"
        });
    }
    // WindowFromPoint can skip the disabled owner.
    GetWindowRect(owner, &mut rect).ok()?;
    if PtInRect(&rect, point).as_bool() {
        return None;
    }
    Some(if copy {
        "pin-layers-copy-out"
    } else {
        "pin-layers-move-out"
    })
}

impl Dialog<'_> {
    pub(super) fn replace_drag(&mut self, drag: Option<Drag>) -> Option<Drag> {
        self.ink.get_mut().reset_path();
        std::mem::replace(&mut self.drag, drag)
    }

    pub(super) unsafe fn cancel(&mut self, h: HWND) {
        self.replace_drag(None);
        if GetCapture() == h {
            let _ = ReleaseCapture();
        }
        tip(h, "pin-layers-tip");
        redraw(h, PREVIEW);
    }

    unsafe fn begin(&mut self, h: HWND, point: POINT) -> Option<Drag> {
        if let Some(index) = row_at(h, point) {
            return self
                .stack
                .layers
                .iter()
                .rev()
                .nth(self.first + index)
                .map(|l| Drag::Row(l.id));
        }
        let (_, rc, pt) = local(h, PREVIEW, point)?;
        let r = paint::fit(self.stack.size, rc);
        if !PtInRect(&r, pt).as_bool() {
            return None;
        }
        if matches!(self.panel.tool, BRUSH | ERASE | MASK) && !self.brush_settings(h) {
            return None;
        }
        if matches!(self.panel.tool, BRUSH | ERASE)
            && (self.active.locked || !self.active.visible || self.active.opacity == 0)
        {
            tip(h, "pin-layers-read-only");
            return None;
        }
        Some(Drag::Canvas(vec![paint::source(self.stack.size, r, pt)]))
    }

    pub(super) unsafe fn pointer(
        &mut self,
        h: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> Option<Action> {
        if msg != WM_LBUTTONDOWN && self.drag.is_none() {
            return None;
        }
        let mut pt = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        if !ClientToScreen(h, &mut pt).as_bool() {
            self.cancel(h);
            return None;
        }
        if msg == WM_LBUTTONDOWN {
            let drag = self.begin(h, pt)?;
            SetCapture(h);
            if GetCapture() == h {
                self.replace_drag(Some(drag));
                redraw(h, PREVIEW);
            }
            return None;
        }
        if GetCapture() != h {
            self.cancel(h);
            return None;
        }
        let copy = wp.0 & MK_CONTROL.0 as usize != 0;
        match self.drag.as_mut()? {
            Drag::Row(_) => {
                if msg == WM_MOUSEMOVE {
                    tip(h, target(h, pt, copy).unwrap_or("pin-layers-tip"));
                }
            }
            Drag::Canvas(path) => {
                let Some((child, rc, p)) = local(h, PREVIEW, pt) else {
                    self.cancel(h);
                    return None;
                };
                let r = paint::fit(self.stack.size, rc);
                let next = paint::source(self.stack.size, r, p);
                if path.last() != Some(&next) {
                    if matches!(self.panel.tool, MOVE | BOX) {
                        path.truncate(1);
                    }
                    if path.len() == mask::MAX_POINTS {
                        self.cancel(h);
                        tip(h, "pin-layers-too-long");
                        return None;
                    }
                    let damage = guides::damage(self.panel, r, path, next);
                    path.push(next);
                    if !InvalidateRect(Some(child), damage.as_ref().map(std::ptr::from_ref), false)
                        .as_bool()
                    {
                        redraw(h, PREVIEW);
                    }
                }
            }
        }
        if msg != WM_LBUTTONUP {
            return None;
        }
        let drag = self.replace_drag(None)?;
        let _ = ReleaseCapture();
        redraw(h, PREVIEW);
        match drag {
            Drag::Row(layer) => {
                if let Some(index) = row_at(h, pt) {
                    let hit = self.stack.layers.iter().rev().nth(self.first + index)?;
                    return (hit.id == layer && layer != self.stack.selected)
                        .then_some(Action::Edit(Edit::Select(layer)));
                }
                tip(h, "pin-layers-tip");
                target(h, pt, copy)?;
                Some(Action::Drop {
                    point: pt,
                    copy,
                    layer,
                })
            }
            Drag::Canvas(path) => self.finish_path(h, path),
        }
    }

    pub(super) fn select_path(&mut self, points: Vec<Coord>) -> bool {
        let panel = &mut self.panel;
        if !mask::select(&mut panel.selection, panel.tool, points, panel.radius) {
            return false;
        }
        // Only MASK -> Paint with a new final stroke preserves the entire prefix.
        if !matches!(&panel.selection, Some(Selection::Paint(strokes)) if strokes.len() > 1) {
            self.ink.get_mut().invalidate_base();
        }
        true
    }

    unsafe fn finish_path(&mut self, h: HWND, points: Vec<Coord>) -> Option<Action> {
        let start = *points.first()?;
        let end = *points.last()?;
        let panel = &mut self.panel;
        match panel.tool {
            MOVE if start == end => {
                let id = self.stack.hit(start)?;
                (id != self.stack.selected).then_some(Action::Edit(Edit::Select(id)))
            }
            MOVE if self.active.locked || !self.active.visible => {
                tip(h, "pin-layers-read-only");
                None
            }
            MOVE => Some(Action::Edit(Edit::Move(end.0 - start.0, end.1 - start.1))),
            BRUSH | ERASE => {
                let [b, g, r, _] = panel.rgb.to_le_bytes();
                Some(Action::Edit(Edit::Stroke {
                    points,
                    radius: panel.radius,
                    color: (panel.tool == BRUSH).then_some([b, g, r, 255]),
                }))
            }
            _ => {
                if !self.select_path(points) {
                    tip(h, "pin-layers-invalid-selection");
                    return None;
                }
                tip(h, "pin-layers-selection-tip");
                self.update_selection(h);
                None
            }
        }
    }
}
