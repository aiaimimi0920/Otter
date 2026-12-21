//! Unified multi-select / group outer frame and live drag alignment snap guides.
use crate::{
    editor::{Editor, Stroke},
    group_bounds::{self, Bounds},
    viewport::{Point, Viewport},
};
use windows::Win32::Graphics::Direct2D::{Common::*, *};

const SNAP_EPS_DIP: f32 = 4.0;

fn stroke_for<'a>(
    editor: &'a Editor,
    group_preview: &'a [(usize, Stroke)],
    index: usize,
) -> &'a Stroke {
    group_preview
        .binary_search_by_key(&index, |(i, _)| *i)
        .ok()
        .map(|pos| &group_preview[pos].1)
        .unwrap_or(&editor.elements()[index])
}

fn union_bounds(
    editor: &Editor,
    group_preview: &[(usize, Stroke)],
    indices: &[usize],
    offset: Point,
) -> Option<Bounds> {
    let mut out: Option<Bounds> = None;
    for &idx in indices {
        let b = group_bounds::bounds(stroke_for(editor, group_preview, idx))?;
        let shifted = Bounds {
            low: Point {
                x: b.low.x + offset.x,
                y: b.low.y + offset.y,
            },
            high: Point {
                x: b.high.x + offset.x,
                y: b.high.y + offset.y,
            },
        };
        if let Some(acc) = &mut out {
            acc.low.x = acc.low.x.min(shifted.low.x);
            acc.low.y = acc.low.y.min(shifted.low.y);
            acc.high.x = acc.high.x.max(shifted.high.x);
            acc.high.y = acc.high.y.max(shifted.high.y);
        } else {
            out = Some(shifted);
        }
    }
    out
}

pub(super) struct GuideState<'a> {
    pub editor: &'a Editor,
    pub viewport: Viewport,
    pub group: Option<&'a Vec<usize>>,
    pub group_preview: &'a [(usize, Stroke)],
    pub selection_drag: Option<(Point, Point)>,
    pub selected: Option<usize>,
}

/// Draw a unified lime bounding outline for multi-selection/groups and live alignment snap guides
/// while dragging any annotation or group near unselected siblings.
pub(super) unsafe fn draw(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    s: GuideState<'_>,
) {
    let vp = s.viewport;
    let to_screen = |p: Point| D2D_POINT_2F {
        x: vp.origin.x + p.x * vp.scale,
        y: vp.origin.y + p.y * vp.scale,
    };

    if let Some(indices) = s.group {
        if indices.len() > 1 {
            if let Some(u) = union_bounds(s.editor, s.group_preview, indices, Point::default()) {
                let a = to_screen(u.low);
                let b = to_screen(u.high);
                let grouped = s.editor.selection_is_grouped(indices);
                brush.SetColor(&D2D1_COLOR_F {
                    r: if grouped { 0.85 } else { 0.18 },
                    g: if grouped { 1.0 } else { 0.84 },
                    b: if grouped { 0.22 } else { 1.0 },
                    a: if grouped { 0.95 } else { 0.75 },
                });
                let rc = D2D_RECT_F {
                    left: a.x - 5.0,
                    top: a.y - 5.0,
                    right: b.x + 5.0,
                    bottom: b.y + 5.0,
                };
                target.DrawRectangle(&rc, brush, if grouped { 1.4 } else { 1.0 }, None);
            }
        }
    }

    let Some((_, drag_offset)) = s.selection_drag else {
        return;
    };
    let moving: Vec<usize> = if let Some(indices) = s.group {
        indices.clone()
    } else if let Some(idx) = s.selected {
        vec![idx]
    } else {
        return;
    };
    let extra_offset = if s.group_preview.is_empty() {
        drag_offset
    } else {
        Point::default()
    };
    let Some(active) = union_bounds(s.editor, s.group_preview, &moving, extra_offset) else {
        return;
    };
    let eps = SNAP_EPS_DIP / vp.scale.max(0.05);
    let ax = [active.low.x, active.center().x, active.high.x];
    let ay = [active.low.y, active.center().y, active.high.y];

    brush.SetColor(&D2D1_COLOR_F {
        r: 0.85,
        g: 1.0,
        b: 0.22,
        a: 0.88,
    });
    for (idx, stroke) in s.editor.elements().iter().enumerate() {
        if moving.binary_search(&idx).is_ok() {
            continue;
        }
        let Some(other) = group_bounds::bounds(stroke) else {
            continue;
        };
        let ox = [other.low.x, other.center().x, other.high.x];
        let oy = [other.low.y, other.center().y, other.high.y];
        for &x in &ax {
            if ox.iter().any(|&tx| (tx - x).abs() <= eps) {
                let y0 = active.low.y.min(other.low.y);
                let y1 = active.high.y.max(other.high.y);
                target.DrawLine(
                    to_screen(Point { x, y: y0 }),
                    to_screen(Point { x, y: y1 }),
                    brush,
                    1.0,
                    None,
                );
            }
        }
        for &y in &ay {
            if oy.iter().any(|&ty| (ty - y).abs() <= eps) {
                let x0 = active.low.x.min(other.low.x);
                let x1 = active.high.x.max(other.high.x);
                target.DrawLine(
                    to_screen(Point { x: x0, y }),
                    to_screen(Point { x: x1, y }),
                    brush,
                    1.0,
                    None,
                );
            }
        }
    }
}
