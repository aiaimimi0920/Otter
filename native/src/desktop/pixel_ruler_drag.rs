//! Manual source-coordinate rulers. No pixel sampling and no system input injection.
use super::*;
use collection::Draft;
use otter_core::pixel_rulers::{Kind, Mark, LIMIT};

fn local_pin(c: &Canvas) -> bool {
    c.pinned
        && !c.live_pin
        && c.minified.is_none()
        && c.extension_views
            .as_ref()
            .is_none_or(|v| v.is_empty_or_local_ocr())
}
unsafe fn geometry(hwnd: HWND, c: &Canvas) -> Option<Geometry> {
    let mut r = RECT::default();
    GetClientRect(hwnd, &mut r).ok()?;
    Geometry::local(
        c,
        [r.right.max(0) as u32, r.bottom.max(0) as u32],
        GetDpiForWindow(hwnd),
    )
}
pub(in crate::desktop) unsafe fn gesture(
    hwnd: HWND,
    s: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> bool {
    if msg == WM_LBUTTONDBLCLK && s.canvas.borrow().ruler.enabled {
        return gesture(hwnd, s, WM_LBUTTONDOWN, wp, lp);
    }
    // Keep the .29 caption-hit fix: never enter the OS move loop in ruler mode.
    if msg == WM_NCLBUTTONDOWN && wp.0 == HTCAPTION as usize && s.canvas.borrow().ruler.enabled {
        let mut p = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        if ScreenToClient(hwnd, &mut p).as_bool() {
            gesture(
                hwnd,
                s,
                WM_LBUTTONDOWN,
                WPARAM(1),
                LPARAM(p.x as u16 as isize | ((p.y as u16 as isize) << 16)),
            );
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
            | WM_CONTEXTMENU
    ) {
        return false;
    }
    let editable = super::super::group_lock::pin::locks(s).allows_edit();
    if msg == WM_LBUTTONDOWN && s.canvas.borrow().ruler.enabled {
        // Ruler dispatch precedes the group's ordinary mouse-input path.
        if !editable {
            return false;
        }
        if !super::super::procedure::focus_host(hwnd, s) {
            return true;
        }
    }
    let Ok(mut c) = s.canvas.try_borrow_mut() else {
        return false;
    };
    if msg == WM_CONTEXTMENU {
        // Locks still allow the ordinary context menu, but not geometry edits.
        if lp.0 == -1
            || !editable
            || !local_pin(&c)
            || s.resolved_display.borrow().is_some()
            || !display_snapshot::settled(&c)
            || !c.ruler.list.current(&c.editor)
            || !c.ruler.list.visible(c.ruler.enabled)
        {
            return false;
        }
        let mut p = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        let Some(g) = geometry(hwnd, &c) else {
            return false;
        };
        if !ScreenToClient(hwnd, &mut p).as_bool() {
            return false;
        }
        let Some(p) = g.point([p.x, p.y], false) else {
            return false;
        };
        let Some(i) = c.ruler.list.top(p, 6. * g.units()) else {
            return false;
        };
        let release = c.ruler.list.cancel();
        c.ruler.list.marks.remove(i);
        c.ruler.list.marks_changed();
        drop(c);
        if release && GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        return true;
    }
    if !c.ruler.enabled {
        return false;
    }
    let escape = msg == WM_KEYDOWN && wp.0 == VK_ESCAPE.0 as usize;
    if escape
        || matches!(msg, WM_KILLFOCUS | WM_CANCELMODE | WM_SIZE | WM_DPICHANGED)
        || (msg == WM_CAPTURECHANGED && c.ruler.list.draft.as_ref().is_some_and(|d| d.active))
    {
        let active = c.ruler.list.cancel();
        if escape {
            c.ruler.enabled = false;
        }
        c.ruler.clear();
        drop(c);
        if active && GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        if escape {
            super::super::tool_panel::refresh(hwnd);
        }
        return escape;
    }
    let p = [lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32];
    if msg == WM_LBUTTONDOWN {
        if !local_pin(&c) || s.resolved_display.borrow().is_some() || !display_snapshot::settled(&c)
        {
            return true;
        }
        let Some(g) = geometry(hwnd, &c) else {
            return true;
        };
        let Some(p) = g.point(p, false) else {
            return true;
        };
        let stamp = display_snapshot::Stamp::geometry(&c);
        if c.ruler
            .list
            .draft
            .as_ref()
            .is_some_and(|d| d.invalid || !d.stamp.matches(&c, None) || d.geometry != g)
        {
            c.ruler.list.cancel();
            return true;
        }
        let Canvas { ruler, editor, .. } = &mut *c;
        ruler.list.bind(editor);
        if let Some(d) = ruler.list.draft.as_mut().filter(|d| d.second && !d.active) {
            d.mark.points[2] = p;
            ruler.list.commit();
        } else {
            let handle = ruler.list.handle(p, 6. * g.units());
            if handle.is_none() && !ruler.list.single && ruler.list.marks.len() >= LIMIT {
                return true;
            }
            let (mark, replace, handle) = if let Some((i, h)) = handle {
                (ruler.list.marks[i].clone(), Some(i), h)
            } else {
                (
                    Mark {
                        kind: ruler.list.kind,
                        points: [p; 3],
                        bounds: [
                            g.source[0],
                            g.source[1],
                            f64::from(g.output[0]),
                            f64::from(g.output[1]),
                        ],
                        em: (12. * g.units() * f64::from(g.dpi) / 96.).clamp(1., 512.) as f32,
                    },
                    None,
                    if ruler.list.kind == Kind::Angle { 0 } else { 1 },
                )
            };
            ruler.list.draft = Some(Draft {
                mark,
                replace,
                handle,
                active: true,
                second: false,
                invalid: false,
                geometry: g,
                stamp,
            });
            ruler.list.overlay_changed();
        }
        let capture = ruler.list.draft.as_ref().is_some_and(|d| d.active);
        drop(c);
        if capture {
            SetCapture(hwnd);
            if GetCapture() != hwnd {
                s.canvas.borrow_mut().ruler.list.cancel();
            }
        }
    } else if matches!(msg, WM_LBUTTONUP | WM_MOUSEMOVE) {
        let Some(d) = c.ruler.list.draft.as_ref() else {
            return msg == WM_LBUTTONUP || wp.0 & 1 != 0;
        };
        let valid =
            !d.invalid && d.stamp.matches(&c, None) && geometry(hwnd, &c) == Some(d.geometry);
        let d = c.ruler.list.draft.as_mut().unwrap();
        if !valid {
            d.invalid = true;
        }
        if !d.invalid {
            if let Some(p) = d.geometry.point(p, true) {
                d.mark.points[if d.second { 2 } else { d.handle }] = p;
            }
        }
        if msg == WM_LBUTTONUP && d.active {
            d.active = false;
            if !d.invalid
                && d.replace.is_none()
                && d.mark.kind == Kind::Angle
                && otter_core::pixel_rulers::distance(d.mark.points[0], d.mark.points[1]) >= 0.5
            {
                d.second = true;
                // The first press is endpoint A; the release is vertex B.
                // Geometry always stores [vertex, A, C], including the draft.
                d.mark.points[2] = d.mark.points[0];
                c.ruler.list.overlay_changed();
            } else {
                c.ruler.list.commit();
            }
        } else {
            c.ruler.list.overlay_changed();
        }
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
