//! Opacity-handle gestures scrub direct alpha without scrollbars or text badges; previews write no history, and release commits one batch style entry.
use super::canvas::Canvas;
#[cfg(test)]
use crate::editor::Tool;
use crate::viewport::Point;
use windows::{
    core::Interface,
    Win32::Graphics::Direct2D::{Common::*, *},
};

const MIN_OPACITY: f32 = 0.05;
const SCRUB_SPAN_DIP: f32 = 120.0;

pub(super) struct Drag {
    revision: u64,
    start: Point,
    originals: Vec<(usize, f32)>,
    delta: f32,
}

#[cfg(test)]
pub(super) fn position(canvas: &Canvas) -> Option<Point> {
    super::transform_handle_layout::all_positions(canvas).2
}

impl Canvas {
    pub(super) fn begin_opacity_at(&mut self, screen: Point) -> bool {
        let indices = self.selected_indices();
        if indices.is_empty() {
            return false;
        }
        let originals: Vec<(usize, f32)> = indices
            .iter()
            .map(|&index| (index, self.editor.elements()[index].opacity))
            .collect();
        self.group_preview = indices
            .iter()
            .map(|&index| (index, self.editor.elements()[index].clone()))
            .collect();
        self.opacity_drag = Some(Drag {
            revision: self.editor.revision(),
            start: screen,
            originals,
            delta: 0.0,
        });
        let start = self.viewport.image_point(screen);
        self.selection_drag = Some((start, Point::default()));
        true
    }

    pub(super) fn move_opacity_handle(&mut self, screen: Point) -> bool {
        let Some(drag) = self.opacity_drag.as_ref() else {
            return false;
        };
        if drag.revision != self.editor.revision() {
            self.cancel_gesture();
            return true;
        }
        if !screen.x.is_finite() || !screen.y.is_finite() {
            return false;
        }
        let raw_delta = ((screen.x - drag.start.x) - (screen.y - drag.start.y)) / SCRUB_SPAN_DIP;
        let delta = raw_delta.clamp(-1.0, 1.0);
        if (delta - drag.delta).abs() <= 0.001 {
            return false;
        }
        for (pos, (_, preview)) in self.group_preview.iter_mut().enumerate() {
            if let Some(&(_, base)) = drag.originals.get(pos) {
                preview.opacity = (base + delta).clamp(MIN_OPACITY, 1.0);
            }
        }
        self.opacity_drag.as_mut().unwrap().delta = delta;
        true
    }

    pub(super) fn commit_opacity_handle(&mut self) {
        let Some(drag) = self.opacity_drag.take() else {
            return;
        };
        self.selection_drag = None;
        self.group_preview = Vec::new();
        if drag.revision != self.editor.revision() || drag.delta.abs() <= 0.001 {
            return;
        }
        let updates: Vec<(usize, f32)> = drag
            .originals
            .iter()
            .map(|&(index, base)| (index, (base + drag.delta).clamp(MIN_OPACITY, 1.0)))
            .collect();
        let indices: Vec<usize> = updates.iter().map(|&(index, _)| index).collect();
        match self.editor.restyle_opacities(&updates) {
            Ok(true) => {
                let revision = self.editor.revision();
                self.selected = indices.first().map(|&index| (index, revision));
                self.multi_selection = (indices.len() > 1).then_some((indices, revision));
            }
            Ok(false) => {}
            Err(error) => eprintln!("native-opacity-handle: {error:?}; preview discarded"),
        }
    }

    pub(super) fn selected_opacity_level(&self) -> f32 {
        if !self.group_preview.is_empty() && self.opacity_drag.is_some() {
            let sum: f32 = self.group_preview.iter().map(|(_, s)| s.opacity).sum();
            return (sum / self.group_preview.len() as f32).clamp(0.0, 1.0);
        }
        let indices = self.selected_indices_ref();
        if indices.is_empty() {
            return 1.0;
        }
        let sum: f32 = indices
            .iter()
            .filter_map(|&i| self.editor.elements().get(i))
            .map(|s| s.opacity)
            .sum();
        (sum / indices.len() as f32).clamp(0.0, 1.0)
    }
}

pub(super) unsafe fn draw(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    point: Option<Point>,
    alpha_level: f32,
) -> windows::core::Result<()> {
    let Some(point) = point else { return Ok(()) };
    // GPU and software targets can belong to different Direct2D factories.
    let geometry = droplet_geometry(&target.GetFactory()?, point)?;
    let fill_alpha = alpha_level.clamp(0.0, 1.0) * 0.35;
    if fill_alpha > 0.01 {
        brush.SetColor(&D2D1_COLOR_F {
            r: 0.1,
            g: 0.8,
            b: 1.0,
            a: fill_alpha,
        });
        target.FillGeometry(&geometry, brush, None);
    }
    brush.SetColor(&D2D1_COLOR_F {
        r: 0.1,
        g: 0.8,
        b: 1.0,
        a: 1.0,
    });
    target.DrawGeometry(&geometry, brush, 1.5, None);
    Ok(())
}

unsafe fn droplet_geometry(
    factory: &ID2D1Factory,
    center: Point,
) -> windows::core::Result<ID2D1Geometry> {
    let path = factory.CreatePathGeometry()?;
    let sink = path.Open()?;
    let tip = D2D_POINT_2F {
        x: center.x,
        y: center.y - 5.4,
    };
    let right = D2D_POINT_2F {
        x: center.x + 3.9,
        y: center.y + 0.5,
    };
    let left = D2D_POINT_2F {
        x: center.x - 3.9,
        y: center.y + 0.5,
    };
    sink.BeginFigure(tip, D2D1_FIGURE_BEGIN_FILLED);
    sink.AddLine(right);
    sink.AddArc(&D2D1_ARC_SEGMENT {
        point: left,
        size: D2D_SIZE_F {
            width: 4.1,
            height: 4.1,
        },
        rotationAngle: 0.0,
        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
        arcSize: D2D1_ARC_SIZE_LARGE,
    });
    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    sink.Close()?;
    path.cast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_drag_adjusts_single_and_group_opacity_with_single_undo_step() {
        let mut canvas = Canvas::new(Some(super::super::image::Image {
            width: 160,
            height: 120,
            pixels: vec![255; 160 * 120 * 4].into(),
        }))
        .unwrap();
        canvas.viewport = crate::viewport::Viewport {
            origin: Point::default(),
            scale: 1.0,
        };
        for x in [24.0, 64.0] {
            canvas
                .editor
                .begin(Tool::Rectangle, Point { x, y: 24.0 })
                .unwrap();
            canvas
                .editor
                .extend(Point {
                    x: x + 24.0,
                    y: 54.0,
                })
                .unwrap();
            assert!(canvas.editor.commit());
        }
        canvas.select_tool(Tool::Select);
        let rev = canvas.editor.revision();
        canvas.selected = Some((0, rev));
        canvas.multi_selection = Some((vec![0, 1], rev));

        let handle = position(&canvas).expect("opacity handle");
        let left_drag = Point {
            x: handle.x - 60.0,
            y: handle.y,
        };
        assert!(canvas.pointer_down(handle));
        assert!(canvas.opacity_drag.is_some());
        assert!(canvas.pointer_move(left_drag));
        assert!((canvas.group_preview[0].1.opacity - 0.5).abs() < 0.02);
        assert!((canvas.group_preview[1].1.opacity - 0.5).abs() < 0.02);
        assert_eq!(canvas.editor.revision(), rev);

        assert!(canvas.pointer_up(left_drag));
        assert!(canvas.opacity_drag.is_none());
        assert!((canvas.editor.elements()[0].opacity - 0.5).abs() < 0.02);
        assert!((canvas.editor.elements()[1].opacity - 0.5).abs() < 0.02);

        assert!(canvas.editor.undo());
        assert_eq!(canvas.editor.elements()[0].opacity, 1.0);
        assert_eq!(canvas.editor.elements()[1].opacity, 1.0);
        assert!(canvas.editor.redo());
        assert!((canvas.editor.elements()[0].opacity - 0.5).abs() < 0.02);
    }
}
