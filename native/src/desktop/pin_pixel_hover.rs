//! A clean submitted frame precedes every hover read; annotations/redactions are never bypassed.
use super::{canvas::Canvas, display_frame::Frame, display_snapshot, State};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1RenderTarget;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    WM_CANCELMODE, WM_KILLFOCUS, WM_MOUSEMOVE, WM_NCMOUSEMOVE,
};
#[path = "pin_pixel_hover_paint.rs"]
mod paint;
#[derive(Default)]
pub(super) struct Hud {
    pointer: Option<(i32, i32)>,
    view: Option<(display_snapshot::Stamp, [u32; 3], [f32; 3])>,
    reading: Option<paint::Reading>,
    pending: bool,
}
impl Hud {
    pub unsafe fn paint(&self, target: &ID2D1RenderTarget) -> Result<()> {
        if let Some(reading) = &self.reading {
            reading.paint(target)?;
        }
        Ok(())
    }
    fn invalidate(&mut self) {
        self.reading = None;
        self.pending = true;
    }
}
pub(super) unsafe fn observe(hwnd: HWND, state: &State, message: u32, lp: LPARAM) {
    if !matches!(
        message,
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_NCMOUSEMOVE | WM_KILLFOCUS | WM_CANCELMODE
    ) {
        return;
    }
    let Ok(mut canvas) = state.canvas.try_borrow_mut() else {
        return;
    };
    let pointer = if message == WM_MOUSEMOVE && canvas.pixel_view.show_grid {
        let mut tracking = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            ..Default::default()
        };
        TrackMouseEvent(&mut tracking)
            .ok()
            .map(|_| (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32))
    } else {
        None
    };
    if canvas.pixel_hover.pointer != pointer {
        canvas.pixel_hover.pointer = pointer;
        canvas.pixel_hover.invalidate();
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
pub(super) fn prepare(canvas: &mut Canvas, frame: Option<&Frame>, allowed: bool, extent: [u32; 3]) {
    let viewport = [
        canvas.viewport.origin.x,
        canvas.viewport.origin.y,
        canvas.viewport.scale,
    ];
    if !allowed
        || !canvas.pinned
        || canvas.tool != crate::editor::Tool::Pan
        || canvas.crop_mode
        || !canvas.pixel_view.show_grid
        || !display_snapshot::settled(canvas)
    {
        canvas.pixel_hover.reading = None;
        canvas.pixel_hover.view = None;
        canvas.pixel_hover.pending = false;
        return;
    }
    let same = canvas
        .pixel_hover
        .view
        .as_ref()
        .is_some_and(|(stamp, old_extent, old_viewport)| {
            stamp.matches(canvas, frame) && *old_extent == extent && *old_viewport == viewport
        });
    if !same {
        let stamp = display_snapshot::Stamp::capture(canvas, frame);
        canvas.pixel_hover.view = Some((stamp, extent, viewport));
        canvas.pixel_hover.invalidate();
    }
}
pub(super) unsafe fn submitted(hwnd: HWND, state: &State) {
    if !display_snapshot::ready(state) {
        return;
    }
    let mut canvas = state.canvas.borrow_mut();
    if !canvas.pixel_hover.pending {
        return;
    }
    canvas.pixel_hover.pending = false;
    let Some(point) = canvas.pixel_hover.pointer.filter(|p| p.0 >= 0 && p.1 >= 0) else {
        return;
    };
    let frame = state.resolved_display.borrow();
    if !canvas
        .pixel_hover
        .view
        .as_ref()
        .is_some_and(|(stamp, _, _)| stamp.matches(&canvas, frame.as_ref()))
    {
        return;
    }
    let Some(geometry) = canvas
        .pixel_geometry()
        .filter(|g| canvas.pixel_view.grid_opacity(g.step.0) > 0.05)
    else {
        return;
    };
    let point_f = (point.0 as f32 + 0.5, point.1 as f32 + 0.5);
    if geometry.hit(point_f).is_none() {
        return;
    }
    // Sample exactly one pixel after the upper annotation pass. Fail closed on readback failure.
    let Ok(flat) = canvas.ruler_strip(super::ruler_surface::Strip {
        x: point.0 as u32,
        y: point.1 as u32,
        w: 1,
        h: 1,
    }) else {
        return;
    };
    canvas.pixel_hover.reading = paint::Reading::from_presented(geometry, point_f, &flat.pixels);
    if canvas.pixel_hover.reading.is_some() {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crisp_pixel_hover_hud_never_enters_display_snapshot() {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let image = crate::desktop::image::Image {
            width: 4,
            height: 4,
            pixels: [0, 0, 0, 255].repeat(16).into(),
        };
        let mut canvas = Canvas::new(Some(image)).unwrap();
        canvas.pinned = true;
        let capture = |c: &Canvas| {
            let (image, editor) = display_snapshot::capture(c, None).unwrap();
            crate::desktop::export::style::Snapshot::default()
                .encoded_png(&image, &editor, 1.)
                .unwrap()
        };
        let clean = capture(&canvas);
        canvas.pixel_view.toggle_grid();
        canvas.pixel_hover.reading = Some(paint::Reading {
            cell: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                left: 0.,
                top: 0.,
                right: 32.,
                bottom: 32.,
            },
            pixel: (0, 0),
            rgb: [255, 0, 255],
        });
        assert_eq!(capture(&canvas), clean);
    }
}
