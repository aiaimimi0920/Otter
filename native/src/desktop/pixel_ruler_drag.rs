//! Manual measurements use only the geometry of the current local pin. No pixel reads.
use super::*;
pub(super) struct Segment {
    pub start: [i32; 2],
    pub reading: Reading,
    pub active: bool,
    pub invalid: bool,
    geometry: Geometry,
    stamp: display_snapshot::Stamp,
}
impl Segment {
    pub fn valid(&self, c: &Canvas, client: [u32; 2], dpi: u32) -> bool {
        self.stamp.matches(c, None) && Geometry::local(c, client, dpi) == Some(self.geometry)
    }
    fn update(&mut self, p: [i32; 2]) {
        let g = self.geometry;
        for axis in 0..2 {
            let logical = |v: i32| {
                ((v as f64 + 0.5 - g.origin[axis]) / g.extent[axis] * g.output[axis] as f64)
                    .floor()
                    .clamp(0., f64::from(g.output[axis] - 1)) as i32
            };
            let lo = (g.origin[axis] - 0.5).ceil().max(0.) as i32;
            let hi = (((g.origin[axis] + g.extent[axis] - 0.5).ceil() as i32)
                .min(g.client[axis] as i32)
                - 1)
            .max(lo);
            let end = p[axis].clamp(lo, hi);
            self.reading.point[axis] = end;
            self.reading.size[axis] = logical(self.start[axis]).abs_diff(logical(end));
        }
    }
}
pub(in crate::desktop) unsafe fn gesture(
    hwnd: HWND,
    s: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> bool {
    // A cached caption hit can arrive just after the menu or shortcut switched
    // modes. Do not hand that press to DefWindowProc's modal system move loop.
    if msg == WM_NCLBUTTONDOWN && wp.0 == HTCAPTION as usize && s.canvas.borrow().ruler.enabled {
        let mut p = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        if ScreenToClient(hwnd, &mut p).as_bool() {
            let packed = LPARAM(p.x as u16 as isize | ((p.y as u16 as isize) << 16));
            gesture(hwnd, s, WM_LBUTTONDOWN, WPARAM(1), packed);
        }
        return true;
    }
    if !matches!(
        msg,
        WM_LBUTTONDOWN
            | WM_MOUSEMOVE
            | WM_LBUTTONUP
            | WM_KEYDOWN
            | WM_KILLFOCUS
            | WM_CANCELMODE
            | WM_CAPTURECHANGED
            | WM_SIZE
            | WM_DPICHANGED
    ) {
        return false;
    }
    // Activating the canvas from its toolbar can synchronously change the
    // document's presentation. Bind the endpoints only *after* that transition.
    if msg == WM_LBUTTONDOWN
        && s.canvas.borrow().ruler.enabled
        && !super::super::procedure::focus_host(hwnd, s)
    {
        return true;
    }
    let Ok(mut c) = s.canvas.try_borrow_mut() else {
        return false;
    };
    if !c.ruler.enabled {
        return false;
    }
    let escape = msg == WM_KEYDOWN && wp.0 == VK_ESCAPE.0 as usize;
    if escape
        || matches!(msg, WM_KILLFOCUS | WM_CANCELMODE | WM_SIZE | WM_DPICHANGED)
        || (msg == WM_CAPTURECHANGED && c.ruler.drag.as_ref().is_some_and(|d| d.active))
    {
        let active = c.ruler.drag.take().is_some_and(|d| d.active);
        if escape {
            c.ruler.enabled = false;
        }
        c.ruler.clear();
        drop(c);
        if active && GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        return escape;
    }
    let p = [lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32];
    if msg == WM_LBUTTONDOWN {
        if !c.pinned
            || c.live_pin
            || c.minified.is_some()
            || c.extension_views.is_some()
            || s.resolved_display.borrow().is_some()
            || !display_snapshot::settled(&c)
        {
            // No trusted measurement for this presentation. Never turn the
            // same press into a pan while the user is in measurement mode.
            return true;
        }
        let mut rect = RECT::default();
        if GetClientRect(hwnd, &mut rect).is_err() {
            return true;
        }
        let dpi = GetDpiForWindow(hwnd);
        let Some(g) = Geometry::local(
            &c,
            [rect.right.max(0) as u32, rect.bottom.max(0) as u32],
            dpi,
        ) else {
            return true;
        };
        if (0..2).any(|i| {
            !(g.extent[i] > 0.
                && g.extent[i].is_finite()
                && g.origin[i].is_finite()
                && (0..g.client[i] as i32).contains(&p[i])
                && (g.origin[i]..g.origin[i] + g.extent[i]).contains(&(p[i] as f64 + 0.5)))
        }) {
            return true;
        }
        c.ruler.drag = Some(Segment {
            start: p,
            geometry: g,
            stamp: display_snapshot::Stamp::capture(&c, None),
            active: true,
            invalid: false,
            reading: Reading {
                point: p,
                edges: [0; 4],
                size: [0; 2],
                margins: [0; 4],
                dpi,
            },
        });
        drop(c);
        SetCapture(hwnd);
        if GetCapture() != hwnd {
            s.canvas.borrow_mut().ruler.drag = None;
        }
    } else if matches!(msg, WM_LBUTTONUP | WM_MOUSEMOVE) {
        let Some(d) = c.ruler.drag.as_mut().filter(|d| d.active) else {
            // Preserve hover tracking (already observed by the window proc),
            // but never let a held/released measurement fall through to Pan.
            return msg == WM_LBUTTONUP || wp.0 & 1 != 0;
        };
        if !d.invalid {
            d.update(p);
        }
        d.active = msg != WM_LBUTTONUP;
        drop(c);
        if msg == WM_LBUTTONUP && GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
    } else {
        return false;
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
    true
}
