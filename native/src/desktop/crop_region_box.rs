//! Unified Region crop/expand 8-handle geometry, cursor mapping, `Alt` symmetric / `Shift` aspect
//! constraints, and unclamped visible-frame coordinate mapping.
use crate::{
    crop_geometry::Rect,
    desktop::canvas::Canvas,
    raster_reframe::IntRect,
    viewport::{Point, Viewport},
};
use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging::{IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE};

const MIN_SPAN: f32 = 4.0;
const MAX_COORD: f32 = 16384.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) enum RegionGesture {
    Handle(Handle),
    Marquee,
}

impl Handle {
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomRight,
        Self::BottomLeft,
        Self::Top,
        Self::Right,
        Self::Bottom,
        Self::Left,
    ];

    pub fn cursor(self) -> PCWSTR {
        match self {
            Self::TopLeft | Self::BottomRight => IDC_SIZENWSE,
            Self::TopRight | Self::BottomLeft => IDC_SIZENESW,
            Self::Top | Self::Bottom => IDC_SIZENS,
            Self::Left | Self::Right => IDC_SIZEWE,
        }
    }

    pub fn position(self, (l, t, r, b): (f32, f32, f32, f32)) -> (f32, f32) {
        let (mx, my) = ((l + r) * 0.5, (t + b) * 0.5);
        match self {
            Self::TopLeft => (l, t),
            Self::Top => (mx, t),
            Self::TopRight => (r, t),
            Self::Right => (r, my),
            Self::BottomRight => (r, b),
            Self::Bottom => (mx, b),
            Self::BottomLeft => (l, b),
            Self::Left => (l, my),
        }
    }
}

pub(in crate::desktop) fn visible_rect(canvas: &Canvas) -> Option<Rect> {
    canvas.editor.annotation_frame().or_else(|| {
        canvas.image.as_ref().map(|img| Rect {
            x: 0.0,
            y: 0.0,
            width: img.width as f64,
            height: img.height as f64,
        })
    })
}

/// Map logical client `screen` point into visible-frame coordinates `[0..W_vis, 0..H_vis]` without clamping.
pub(in crate::desktop) fn vis_point_unclamped(canvas: &Canvas, screen: Point) -> Option<Point> {
    let vis = visible_rect(canvas)?;
    let pt = canvas.viewport.image_point(screen);
    (pt.x.is_finite() && pt.y.is_finite()).then(|| Point {
        x: (pt.x - vis.x as f32).clamp(-MAX_COORD, MAX_COORD),
        y: (pt.y - vis.y as f32).clamp(-MAX_COORD, MAX_COORD),
    })
}

/// Hit-test the 8 blue handles of `vis` in logical client DIPs; scales down smoothly on tiny synthetic test images.
pub(in crate::desktop) fn hit_handle(
    vis: Rect,
    viewport: Viewport,
    screen: Point,
) -> Option<Handle> {
    let l = viewport.origin.x + vis.x as f32 * viewport.scale;
    let t = viewport.origin.y + vis.y as f32 * viewport.scale;
    let r = viewport.origin.x + (vis.x + vis.width) as f32 * viewport.scale;
    let b = viewport.origin.y + (vis.y + vis.height) as f32 * viewport.scale;
    let (hx, hy) = (
        ((r - l) * 0.06).clamp(1.5, 6.0),
        ((b - t) * 0.06).clamp(1.5, 6.0),
    );
    Handle::ALL.into_iter().find(|h| {
        let (px, py) = h.position((l, t, r, b));
        (screen.x - px).abs() <= hx && (screen.y - py).abs() <= hy
    })
}

/// Compute floating-point box `(left, top, right, bottom)` in visible-frame coordinates `[0..W_vis, 0..H_vis]`.
pub(in crate::desktop) fn compute_box(
    vis_size: (f32, f32),
    gesture: RegionGesture,
    start: Point,
    end: Point,
    alt: bool,
    shift: bool,
) -> (f32, f32, f32, f32) {
    let (w, h) = (vis_size.0.max(1.0), vis_size.1.max(1.0));
    match gesture {
        RegionGesture::Marquee => {
            let (mut dx, mut dy) = (end.x - start.x, end.y - start.y);
            if shift {
                let s = dx.abs().max(dy.abs());
                dx = s.copysign(if dx == 0.0 { 1.0 } else { dx });
                dy = s.copysign(if dy == 0.0 { 1.0 } else { dy });
            }
            if alt {
                let (ax, ay) = (dx.abs(), dy.abs());
                (start.x - ax, start.y - ay, start.x + ax, start.y + ay)
            } else {
                let (ex, ey) = (start.x + dx, start.y + dy);
                (
                    start.x.min(ex),
                    start.y.min(ey),
                    start.x.max(ex),
                    start.y.max(ey),
                )
            }
        }
        RegionGesture::Handle(handle) => handle_box((w, h), handle, start, end, alt, shift),
    }
}

fn handle_box(
    (w, h): (f32, f32),
    handle: Handle,
    start: Point,
    end: Point,
    alt: bool,
    shift: bool,
) -> (f32, f32, f32, f32) {
    let (mut l, mut t, mut r, mut b) = (0.0f32, 0.0f32, w, h);
    let (dx, dy) = (end.x - start.x, end.y - start.y);
    let min_half = MIN_SPAN * 0.5;
    match handle {
        Handle::Left | Handle::TopLeft | Handle::BottomLeft => {
            l = dx.min(if alt {
                w * 0.5 - min_half
            } else {
                w - MIN_SPAN
            });
            if alt {
                r = w - l;
            }
        }
        Handle::Right | Handle::TopRight | Handle::BottomRight => {
            r = (w + dx).max(if alt { w * 0.5 + min_half } else { MIN_SPAN });
            if alt {
                l = w - r;
            }
        }
        _ => {}
    }
    match handle {
        Handle::Top | Handle::TopLeft | Handle::TopRight => {
            t = dy.min(if alt {
                h * 0.5 - min_half
            } else {
                h - MIN_SPAN
            });
            if alt {
                b = h - t;
            }
        }
        Handle::Bottom | Handle::BottomLeft | Handle::BottomRight => {
            b = (h + dy).max(if alt { h * 0.5 + min_half } else { MIN_SPAN });
            if alt {
                t = h - b;
            }
        }
        _ => {}
    }
    if shift
        && matches!(
            handle,
            Handle::TopLeft | Handle::TopRight | Handle::BottomRight | Handle::BottomLeft
        )
    {
        let ratio = w / h;
        let (cw, ch) = ((r - l).max(MIN_SPAN), (b - t).max(MIN_SPAN));
        let (tw, th) = if cw / ch >= ratio {
            (cw, (cw / ratio).max(MIN_SPAN))
        } else {
            ((ch * ratio).max(MIN_SPAN), ch)
        };
        if alt {
            (l, r, t, b) = (
                (w - tw) * 0.5,
                (w + tw) * 0.5,
                (h - th) * 0.5,
                (h + th) * 0.5,
            );
        } else {
            match handle {
                Handle::TopLeft => (l, t) = (r - tw, b - th),
                Handle::TopRight => (r, t) = (l + tw, b - th),
                Handle::BottomRight => (r, b) = (l + tw, t + th),
                Handle::BottomLeft => (l, b) = (r - tw, t + th),
                _ => {}
            }
        }
    }
    (l, t, r, b)
}

pub(in crate::desktop) fn is_float_inward(
    (l, t, r, b): (f32, f32, f32, f32),
    (vw, vh): (f32, f32),
) -> bool {
    l >= 0.0 && t >= 0.0 && r <= vw && b <= vh
}

pub(in crate::desktop) fn to_int_rect((l, t, r, b): (f32, f32, f32, f32)) -> IntRect {
    IntRect {
        left: l.round() as i32,
        top: t.round() as i32,
        right: r.round() as i32,
        bottom: b.round() as i32,
    }
}
