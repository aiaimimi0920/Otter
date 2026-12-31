//! Local pointer feedback is not a draft: hovering must never block zoom, export or undo.
use super::{Canvas, MagicEraserMode, Point, State, Tool};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    WM_CANCELMODE, WM_CAPTURECHANGED, WM_DPICHANGED, WM_KILLFOCUS, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCMOUSEMOVE,
};

#[derive(Clone, Debug)]
pub(in crate::desktop) struct Draft {
    pub tool: Tool,
    pub brush_mode: bool,
    pub brush_size: f32,
    pub points: Vec<Point>,
}

fn brush_mode(c: &Canvas) -> bool {
    c.tool == Tool::MagicEraser && c.tool_profiles.magic_eraser.mode == MagicEraserMode::Brush
}

fn available(c: &Canvas) -> bool {
    brush_mode(c)
        && !c.crop_mode
        && !c.ruler.enabled
        && c.minified.is_none()
        && !c.live_pin
        && !c.blocks_wheel()
        && c.image.is_some()
}

pub(in crate::desktop) fn hover(c: &Canvas) -> Option<(Point, f32)> {
    let pointer = c.inpaint_hover?;
    if !available(c) {
        return None;
    }
    Some((
        c.image_point(pointer, false)?,
        c.tool_profiles.magic_eraser.brush_size,
    ))
}

/// Keep the idle pointer in client DIPs and project at paint time, never in the document.
pub(in crate::desktop) unsafe fn observe(hwnd: HWND, state: &State, msg: u32, lp: LPARAM) {
    if !matches!(
        msg,
        WM_MOUSEMOVE
            | WM_LBUTTONUP
            | WM_MOUSELEAVE
            | WM_NCMOUSEMOVE
            | WM_CANCELMODE
            | WM_KILLFOCUS
            | WM_CAPTURECHANGED
            | WM_DPICHANGED
    ) {
        return;
    }
    let Ok(c) = state.canvas.try_borrow() else {
        return;
    };
    let old = c.inpaint_hover;
    let track = matches!(msg, WM_MOUSEMOVE | WM_LBUTTONUP)
        && available(&c)
        && !state.group_locked.get()
        && state.inline_text.try_borrow().is_ok_and(|s| s.is_none());
    drop(c);
    let mut next = track.then(|| crate::desktop::procedure::logical_point(hwnd, lp));
    if next == old {
        return;
    }
    if next.is_some() && old.is_none() {
        let mut tracking = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            ..Default::default()
        };
        if TrackMouseEvent(&mut tracking).is_err() {
            next = None;
        }
    }
    let Ok(mut c) = state.canvas.try_borrow_mut() else {
        return;
    };
    let before = hover(&c);
    c.inpaint_hover = next;
    if hover(&c) != before {
        drop(c);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub(in crate::desktop) fn begin(c: &mut Canvas, screen_pt: Point) -> bool {
    let Some(pt) = c.image_point(screen_pt, false) else {
        return false;
    };
    c.inpaint_draft = Some(Draft {
        tool: c.tool,
        brush_mode: brush_mode(c),
        brush_size: c.tool_profiles.magic_eraser.brush_size,
        points: vec![pt],
    });
    true
}

pub(in crate::desktop) fn extend(c: &mut Canvas, screen_pt: Point) -> bool {
    let Some(draft) = c.inpaint_draft.as_ref() else {
        return false;
    };
    // Captured motion outside the image must not paint a stripe along its nearest edge.
    let pt = if draft.brush_mode {
        let p = c.viewport.image_point(screen_pt);
        if !(p.x.abs() <= 1_000_000. && p.y.abs() <= 1_000_000.) {
            return false;
        }
        p
    } else if let Some(p) = c.image_point(screen_pt, true) {
        p
    } else {
        return false;
    };
    let draft = c.inpaint_draft.as_mut().unwrap();
    let points = &mut draft.points;
    let Some(&last) = points.last() else {
        return false;
    };
    if last == pt {
        return false;
    }
    if points.len() >= 2 {
        let a = points[points.len() - 2];
        let (dx, dy) = (last.x - a.x, last.y - a.y);
        let (ex, ey) = (pt.x - last.x, pt.y - last.y);
        // Coalesce only forward straight runs. Preserve the exact tip, corners and reversals.
        if !draft.brush_mode || (dx * ey == dy * ex && dx * ex + dy * ey > 0.) {
            *points.last_mut().unwrap() = pt;
            return true;
        }
    }
    if points.len() == 4096 {
        // Remain in capture until release, but never silently commit a partial stroke.
        points.clear();
    } else {
        points.push(pt);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_brush_long_runs_keep_reversals_and_leave_the_image_without_painting_its_edge() {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let state = State::new(
            Some(crate::image_decode::Image {
                width: 100,
                height: 80,
                pixels: vec![255; 100 * 80 * 4].into(),
            }),
            true,
        )
        .unwrap();
        let mut c = state.canvas.borrow_mut();
        c.select_tool(Tool::MagicEraser);
        c.tool_profiles.magic_eraser.mode = MagicEraserMode::Brush;
        c.viewport.origin = Point::default();
        c.viewport.scale = 1.;
        let p = |x, y| Point { x, y };
        assert!(begin(&mut c, p(10., 40.)));
        for i in 1..=5000 {
            assert!(extend(&mut c, p(10. + i as f32 / 100., 40.)));
        }
        assert!(!extend(&mut c, p(60., 40.)));
        for pt in [p(-20., 40.), p(-20., 10.), p(10., 10.)] {
            assert!(extend(&mut c, pt));
        }
        let draft = c.inpaint_draft.as_ref().unwrap();
        assert_eq!(
            draft.points,
            [
                p(10., 40.),
                p(60., 40.),
                p(-20., 40.),
                p(-20., 10.),
                p(10., 10.)
            ]
        );
        let mask = otter_core::magic_inpaint::MaskShape::Brush {
            points: draft.points.iter().map(|p| [p.x, p.y]).collect(),
            radius: draft.brush_size / 2.,
        };
        let patch = otter_core::magic_inpaint::inpaint_region(
            &c.image.as_ref().unwrap().pixels,
            (100, 80),
            &mask,
            c.tool_profiles.magic_eraser.engine,
            || false,
        )
        .unwrap();
        let alpha = |x: usize, y: usize| {
            patch.pixels[((y - patch.rect.y) * patch.rect.width + x - patch.rect.x) * 4 + 3]
        };
        assert_eq!((alpha(0, 40), alpha(0, 25), alpha(0, 10)), (255, 0, 255));
    }
}
