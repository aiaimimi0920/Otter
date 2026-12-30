//! Transient readout from the same clamped physical-pixel operation as the preview.
use super::{preview_spec, Canvas};
use crate::{
    raster_strip::{Axis, PreviewOp},
    viewport::Viewport,
};
use windows::Win32::Graphics::Direct2D::{Common::*, *};

pub(in crate::desktop) struct Readout {
    text: String,
    anchor: (f32, f32),
}

fn label((w, h): (u32, u32), delta: Option<i64>) -> String {
    match delta {
        None => format!("{w} × {h} px"),
        Some(d) => format!("{d:+} px · {w} × {h}"),
    }
}

pub(in crate::desktop) fn readout(canvas: &Canvas) -> Option<Readout> {
    let (vis, op, size) = preview_spec(canvas)?;
    let drag = canvas.crop_drag.as_ref()?;
    let (mut x, mut y) = (vis.frame.x as f32, vis.frame.y as f32);
    let delta = match op {
        PreviewOp::Rect(r) => {
            x += r.x as f32;
            y += r.y as f32;
            None
        }
        PreviewOp::Reframe { rect, .. } => {
            x += rect.left as f32;
            y += rect.top as f32;
            None
        }
        PreviewOp::Cut { axis, .. } | PreviewOp::Insert { axis, .. } => Some(match axis {
            Axis::Horizontal => {
                y = drag.start.y.min(drag.end.y);
                size.1 as i64 - vis.size.1 as i64
            }
            Axis::Vertical => {
                x = drag.start.x.min(drag.end.x);
                size.0 as i64 - vis.size.0 as i64
            }
        }),
    };
    Some(Readout {
        text: label(size, delta),
        anchor: (x, y),
    })
}

fn place((x, y): (f32, f32), (w, h): (f32, f32), width: f32) -> Option<D2D_RECT_F> {
    if w < width + 4. || h < 26. {
        return None;
    }
    let left = (x + 10.).clamp(2., w - width - 2.);
    let top = if y >= 34. { y - 32. } else { y.max(0.) + 10. }.clamp(2., h - 24.);
    Some(D2D_RECT_F {
        left,
        top,
        right: left + width,
        bottom: top + 22.,
    })
}

impl Readout {
    pub(in crate::desktop) unsafe fn draw(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        v: Viewport,
    ) -> windows::core::Result<()> {
        let dw = crate::desktop::annotation_text::shared_factory()?;
        let (layout, width) = crate::desktop::silent_capture_toast::text_layout(
            &dw,
            &self.text,
            12.,
            600,
            (320., 22.),
            false,
        )?;
        let s = target.GetSize();
        let origin = (
            v.origin.x + self.anchor.0 * v.scale,
            v.origin.y + self.anchor.1 * v.scale,
        );
        let Some(rect) = place(origin, (s.width, s.height), width.ceil() + 16.) else {
            return Ok(());
        };
        let pill = D2D1_ROUNDED_RECT {
            rect,
            radiusX: 11.,
            radiusY: 11.,
        };
        let old = brush.GetColor();
        brush.SetColor(&D2D1_COLOR_F {
            r: 0.09,
            g: 0.09,
            b: 0.11,
            a: 0.96,
        });
        target.FillRoundedRectangle(&pill, brush);
        brush.SetColor(&D2D1_COLOR_F {
            r: 217. / 255.,
            g: 1.,
            b: 56. / 255.,
            a: 1.,
        });
        target.DrawRoundedRectangle(&pill, brush, 1., None);
        target.DrawTextLayout(
            D2D_POINT_2F {
                x: rect.left + 8.,
                y: rect.top,
            },
            &layout,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
        brush.SetColor(&old);
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn crop_dimensions_use_output_pixels_and_keep_clear_of_top_handles() {
    assert_eq!(label((640, 360), None), "640 × 360 px");
    assert_eq!(label((640, 280), Some(-80)), "-80 px · 640 × 280");
    assert_eq!(label((640, 440), Some(80)), "+80 px · 640 × 440");
    let outer = place((200., 100.), (260., 220.), 120.).unwrap();
    assert!(outer.bottom <= 90. && outer.right < 260.);
    let inner = place((-50., -40.), (260., 220.), 120.).unwrap();
    assert!(inner.top >= 10. && inner.left >= 2.);
    assert!(place((0., 0.), (60., 30.), 120.).is_none());
}
