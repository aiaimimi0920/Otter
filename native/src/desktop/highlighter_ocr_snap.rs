//! Geometry-only OCR text-line snapping for the brush Highlighter submode.
//! Reuses `SnapGeometry` (never retaining OCR text), centers strokes vertically on matched
//! text lines, matches line height, and insets endpoints by `width / 2` for round stroke caps.
use super::{redaction_snap::SnapGeometry, Canvas};
use crate::{editor::Editor, viewport::Point};

const HIT_MARGIN: f32 = 4.0;
const MIN_DRAG_X: f32 = 4.0;

#[derive(Clone, Copy, Debug)]
struct LineBox {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl LineBox {
    fn height(self) -> f32 {
        (self.bottom - self.top).max(1.0)
    }
    fn center_y(self) -> f32 {
        (self.top + self.bottom) * 0.5
    }
}

pub(in crate::desktop) struct Gesture {
    line: LineBox,
    anchor: Point,
    original_width: f32,
}

impl Gesture {
    fn from_geometry(
        geom: &SnapGeometry,
        frame: (Point, Point),
        start: Point,
        original_width: f32,
    ) -> Option<Self> {
        let (w, h) = (geom.source_width, geom.source_height);
        let map = |a: f32, b: f32, value: f64, extent: f64| {
            (f64::from(a) + value * (f64::from(b) - f64::from(a)) / extent) as f32
        };
        let mut best: Option<(f32, LineBox)> = None;
        for &[x, y, rw, rh] in &geom.rects {
            let line = LineBox {
                left: map(frame.0.x, frame.1.x, x, w),
                top: map(frame.0.y, frame.1.y, y, h),
                right: map(frame.0.x, frame.1.x, (x + rw).min(w), w),
                bottom: map(frame.0.y, frame.1.y, (y + rh).min(h), h),
            };
            if line.right <= line.left || line.bottom <= line.top {
                continue;
            }
            if start.y >= line.top - HIT_MARGIN
                && start.y <= line.bottom + HIT_MARGIN
                && start.x >= line.left - HIT_MARGIN * 2.0
                && start.x <= line.right + HIT_MARGIN * 2.0
            {
                let dist = (start.y - line.center_y()).abs();
                if best.is_none_or(|(d, _)| dist < d) {
                    best = Some((dist, line));
                }
            }
        }
        best.map(|(_, line)| Self {
            line,
            anchor: start,
            original_width,
        })
    }

    /// Returns `Some(changed)` while dragging along the matched text line, or `None` if the user
    /// intentionally steers vertically off the line so normal freehand highlighting takes over.
    pub(in crate::desktop) fn update(&self, editor: &mut Editor, end: Point) -> Option<bool> {
        let lh = self.line.height();
        if (end.y - self.line.center_y()).abs() > lh * 1.15 {
            return None;
        }
        let span_x = (end.x - self.anchor.x).abs();
        let width = lh.clamp(6.0, 96.0);
        let half_cap = width * 0.5;
        let raw_l = self
            .anchor
            .x
            .min(end.x)
            .clamp(self.line.left, self.line.right);
        let raw_r = self
            .anchor
            .x
            .max(end.x)
            .clamp(self.line.left, self.line.right);
        let (x0, x1) = if raw_r - raw_l > width {
            (raw_l + half_cap, raw_r - half_cap)
        } else {
            let mid = (raw_l + raw_r) * 0.5;
            (mid, mid)
        };
        let y = self.line.center_y();
        let (start, finish, width) = if span_x < MIN_DRAG_X {
            (self.anchor, self.anchor, self.original_width)
        } else if end.x < self.anchor.x {
            (Point { x: x1, y }, Point { x: x0, y }, width)
        } else {
            (Point { x: x0, y }, Point { x: x1, y }, width)
        };
        match editor.snap_highlighter_line(start, finish, width) {
            Ok(changed) => Some(changed),
            Err(error) => {
                eprintln!("native-highlighter-snap: {error:?}");
                Some(editor.cancel())
            }
        }
    }
}

pub(super) fn begin(c: &mut Canvas, point: Point, geometry: Option<&SnapGeometry>) -> bool {
    let (Some(start), Some(geom), Some(image)) =
        (c.image_point(point, false), geometry, c.image.as_ref())
    else {
        return false;
    };
    let frame = c.editor.annotation_frame().map_or(
        (
            Point::default(),
            Point {
                x: image.width as f32,
                y: image.height as f32,
            },
        ),
        |r| {
            (
                Point {
                    x: r.x as f32,
                    y: r.y as f32,
                },
                Point {
                    x: (r.x + r.width) as f32,
                    y: (r.y + r.height) as f32,
                },
            )
        },
    );
    let Some(draft) = c.editor.draft() else {
        return false;
    };
    if let Some(g) = Gesture::from_geometry(geom, frame, start, draft.width) {
        c.highlighter_snap = Some(g);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlighter_snaps_to_ocr_line_center_height_and_insets_round_caps() {
        let geom = SnapGeometry {
            source_width: 200.0,
            source_height: 100.0,
            rects: vec![[20.0, 30.0, 120.0, 16.0]],
        };
        let frame = (Point::default(), Point { x: 200.0, y: 100.0 });
        let mut editor = Editor::default();
        editor
            .begin_brush_highlighter(Point { x: 24.0, y: 36.0 })
            .unwrap();
        let width = editor.draft().unwrap().width;
        let g = Gesture::from_geometry(&geom, frame, Point { x: 24., y: 36. }, width).unwrap();
        assert_eq!(
            g.update(&mut editor, Point { x: 110.0, y: 40.0 }),
            Some(true)
        );
        let d = editor.draft().unwrap();
        assert_eq!(d.width, 16.0);
        // Round-cap inset = width / 2 = 8.0 from [24.0, 110.0] -> [32.0, 102.0], centered at y = 38.0.
        assert_eq!(
            d.points,
            vec![Point { x: 32.0, y: 38.0 }, Point { x: 102.0, y: 38.0 }]
        );
        assert_eq!(g.update(&mut editor, Point { x: 25., y: 36. }), Some(true));
        assert_eq!(editor.draft().unwrap().points, [g.anchor]);
        assert_eq!(editor.draft().unwrap().width, width);
        assert_eq!(g.update(&mut editor, g.anchor), Some(false));
        let reverse =
            Gesture::from_geometry(&geom, frame, Point { x: 110., y: 36. }, width).unwrap();
        assert_eq!(reverse.update(&mut editor, g.anchor), Some(true));
        assert_eq!(editor.draft().unwrap().points[1].x, 32.);
        // Steering far vertically releases snap to freehand.
        assert_eq!(g.update(&mut editor, Point { x: 110.0, y: 90.0 }), None);
    }
}
