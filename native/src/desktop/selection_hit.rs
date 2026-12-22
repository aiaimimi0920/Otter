//! Query D2D geometry in reverse drawing order on clicks, not every frame; convert tolerance to image coordinates using viewport scale.
use crate::{
    editor::{Editor, Stroke, Tool},
    viewport::{Point, Viewport},
};
use windows::{
    core::{Interface, Result},
    Win32::Graphics::Direct2D::{Common::*, *},
};

pub(super) unsafe fn pick(
    factory: &ID2D1Factory,
    editor: &Editor,
    point: Point,
    tolerance: f32,
) -> Result<Option<usize>> {
    for rank in (0..=5).rev() {
        for (index, stroke) in editor.elements().iter().enumerate().rev() {
            if stroke.tool.render_rank() != rank || !editor.element_effective_visible(index) {
                continue;
            }
            if !editor.element_effective_locked(index)
                && stroke.visible_paint()
                && contains(factory, stroke, point, tolerance)?
            {
                return Ok(Some(index));
            }
        }
    }
    Ok(None)
}

unsafe fn path(factory: &ID2D1Factory, points: &[Point], closed: bool) -> Result<ID2D1Geometry> {
    let geometry = factory.CreatePathGeometry()?;
    let sink = geometry.Open()?;
    sink.BeginFigure(
        convert(points[0]),
        if closed {
            D2D1_FIGURE_BEGIN_FILLED
        } else {
            D2D1_FIGURE_BEGIN_HOLLOW
        },
    );
    for point in &points[1..] {
        sink.AddLine(convert(*point));
    }
    sink.EndFigure(if closed {
        D2D1_FIGURE_END_CLOSED
    } else {
        D2D1_FIGURE_END_OPEN
    });
    sink.Close()?;
    geometry.cast()
}

unsafe fn contains(
    factory: &ID2D1Factory,
    stroke: &Stroke,
    point: Point,
    tolerance: f32,
) -> Result<bool> {
    if stroke.visual_clip().is_some_and(|clip| {
        let (x, y) = (f64::from(point.x), f64::from(point.y));
        x < clip.x || y < clip.y || x >= clip.x + clip.width || y >= clip.y + clip.height
    }) {
        return Ok(false);
    }
    let Some(&a) = stroke.points.first() else {
        return Ok(false);
    };
    if matches!(stroke.tool, Tool::Line | Tool::Arrow) && stroke.points.iter().all(|p| *p == a) {
        return Ok(false);
    }
    let b = *stroke.points.last().unwrap();
    let rect = D2D_RECT_F {
        left: a.x.min(b.x),
        top: a.y.min(b.y),
        right: a.x.max(b.x),
        bottom: a.y.max(b.y),
    };
    let flatten = (tolerance / 8.0).clamp(0.0001, 0.25);
    let point = convert(crate::rotation::rotate(
        point,
        crate::rotation::center(&stroke.points),
        -stroke.rotation,
    ));
    if stroke.paint_alpha.stroke() > 0.0 {
        if let Some(line) = stroke.serial_line() {
            if let Some(arrow) = crate::arrow_geometry::build_path(&line, stroke.width.max(1.0)) {
                let head = path(factory, &arrow.arrow.head, true)?;
                let vp = Viewport {
                    origin: Point::default(),
                    scale: 1.0,
                };
                let shaft = super::annotation_linear::geometry(factory, arrow.shaft(), false, vp)?;
                if head.FillContainsPoint(point, None, flatten)?.as_bool()
                    || shaft
                        .StrokeContainsPoint(
                            point,
                            stroke.width.max(1.0) + 2.0 * tolerance,
                            None,
                            None,
                            flatten,
                        )?
                        .as_bool()
                {
                    return Ok(true);
                }
            }
        }
    }
    // Performance audit optimization (Tier 2.2):
    // `edit_mode::hit_test` calls `pick` on `WM_NCHITTEST` at 240–480Hz while hovering with the edit strip open.
    // Rejecting points outside the unrotated stroke AABB (+ generous stroke/arrow/pressure pad) in 4 float comparisons
    // skips >95% of `ID2D1PathGeometry` allocations and CPU tessellations per mouse sample without false negatives.
    if !matches!(stroke.tool, Tool::Triangle | Tool::Polygon | Tool::Bezier) {
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (a.x, a.y, a.x, a.y);
        for p in &stroke.points[1..] {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
        if let Some((s0, s1)) = stroke.lens_source_box() {
            min_x = min_x.min(s0.x);
            min_y = min_y.min(s0.y);
            max_x = max_x.max(s1.x);
            max_y = max_y.max(s1.y);
        }
        let pad = if stroke.has_straight_arrow() {
            stroke.width * 5.0 + tolerance * 2.0 + 32.0
        } else {
            stroke.width * 2.0 + tolerance * 2.0 + 4.0
        };
        if point.x < min_x - pad
            || point.x > max_x + pad
            || point.y < min_y - pad
            || point.y > max_y + pad
        {
            return Ok(false);
        }
    }
    let mut filled = stroke.visible_fill();
    if stroke.effect_rect {
        let rect = path(factory, &stroke.points, true)?;
        return Ok(rect.FillContainsPoint(point, None, flatten)?.as_bool()
            || rect
                .StrokeContainsPoint(point, tolerance * 2.0, None, None, flatten)?
                .as_bool());
    }
    if stroke.tool == Tool::Paintbrush {
        let path = super::annotation_paintbrush::geometry(
            factory,
            stroke,
            Viewport {
                origin: Point::default(),
                scale: 1.0,
            },
            1.0,
        )?;
        return Ok(path.FillContainsPoint(point, None, flatten)?.as_bool()
            || path
                .StrokeContainsPoint(point, tolerance * 2.0, None, None, flatten)?
                .as_bool());
    }
    let geometry: ID2D1Geometry = match stroke.tool {
        tool @ (Tool::SpotRect | Tool::SpotRounded | Tool::SpotEllipse) => {
            filled = true;
            super::annotations::spotlight::hole(factory, tool, rect, stroke.corner_radius)?
        }
        Tool::Text => {
            filled = true;
            factory.CreateRectangleGeometry(&rect)?.cast()?
        }
        Tool::Magnifier => {
            if let Some((s0, s1)) = stroke.lens_source_box() {
                if point.x >= s0.x - tolerance
                    && point.x <= s1.x + tolerance
                    && point.y >= s0.y - tolerance
                    && point.y <= s1.y + tolerance
                {
                    return Ok(true);
                }
            }
            filled = true;
            let hole_tool = match stroke.lens.map(|l| l.shape).unwrap_or_default() {
                crate::editor::LensShape::Rect => Tool::SpotRect,
                crate::editor::LensShape::Rounded => Tool::SpotRounded,
                crate::editor::LensShape::Ellipse => Tool::SpotEllipse,
            };
            super::annotations::spotlight::hole(factory, hole_tool, rect, stroke.corner_radius)?
        }
        Tool::Rectangle => factory.CreateRectangleGeometry(&rect)?.cast()?,
        Tool::RoundedRectangle => factory
            .CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                rect,
                radiusX: stroke.corner_radius.min((rect.right - rect.left) / 2.0),
                radiusY: stroke.corner_radius.min((rect.bottom - rect.top) / 2.0),
            })?
            .cast()?,
        Tool::Serial => {
            filled = true;
            factory
                .CreateEllipseGeometry(&D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: (a.x + b.x) / 2.0,
                        y: (a.y + b.y) / 2.0,
                    },
                    radiusX: (a.x - b.x).abs() / 2.0,
                    radiusY: (a.y - b.y).abs() / 2.0,
                })?
                .cast()?
        }
        Tool::Ellipse => factory
            .CreateEllipseGeometry(&D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: (a.x + b.x) / 2.0,
                    y: (a.y + b.y) / 2.0,
                },
                radiusX: (a.x - b.x).abs() / 2.0,
                radiusY: (a.y - b.y).abs() / 2.0,
            })?
            .cast()?,
        Tool::Triangle | Tool::Polygon => super::annotation_polygons::geometry(
            factory,
            stroke,
            Viewport {
                origin: Point::default(),
                scale: 1.0,
            },
        )?
        .cast()?,
        _ if stroke.has_straight_arrow() => {
            filled = false;
            let Some(arrow) = crate::arrow_geometry::build_path(&stroke.points, stroke.width)
            else {
                return Ok(false);
            };
            let viewport = Viewport {
                origin: Point::default(),
                scale: 1.0,
            };
            let head = super::annotation_linear::geometry(
                factory,
                arrow.arrow.head.into_iter(),
                true,
                viewport,
            )?;
            if head.FillContainsPoint(point, None, flatten)?.as_bool()
                || head
                    .StrokeContainsPoint(point, tolerance * 2.0, None, None, flatten)?
                    .as_bool()
            {
                return Ok(true);
            }
            super::annotation_linear::geometry(factory, arrow.shaft(), false, viewport)?.cast()?
        }
        Tool::Bezier => {
            filled = false;
            if stroke.arrow {
                if let Some((shaft, head)) = super::annotation_bezier::arrow_paths(
                    factory,
                    stroke,
                    Viewport {
                        origin: Point::default(),
                        scale: 1.0,
                    },
                )? {
                    if head.FillContainsPoint(point, None, flatten)?.as_bool()
                        || head
                            .StrokeContainsPoint(point, tolerance * 2.0, None, None, flatten)?
                            .as_bool()
                    {
                        return Ok(true);
                    }
                    return Ok(shaft
                        .StrokeContainsPoint(
                            point,
                            stroke.width + tolerance * 2.0,
                            None,
                            None,
                            flatten,
                        )?
                        .as_bool());
                }
            }
            super::annotation_bezier::geometry(
                factory,
                stroke,
                Viewport {
                    origin: Point::default(),
                    scale: 1.0,
                },
            )?
            .cast()?
        }
        Tool::Brush
        | Tool::Highlighter
        | Tool::Line
        | Tool::Polyline
        | Tool::Mosaic
        | Tool::Blur => {
            filled = false;
            if stroke.points.len() == 1 {
                if stroke.tool == Tool::Line {
                    return Ok(false);
                }
                return Ok((point.x - a.x).hypot(point.y - a.y) <= stroke.width / 2.0 + tolerance);
            }
            path(factory, &stroke.points, false)?
        }
        Tool::Pan
        | Tool::Select
        | Tool::Arrow
        | Tool::Paintbrush
        | Tool::Eraser
        | Tool::MagicEraser
        | Tool::Simplify => return Ok(false),
    };
    if filled && geometry.FillContainsPoint(point, None, flatten)?.as_bool() {
        return Ok(true);
    }
    if !stroke.visible_outline() && !matches!(stroke.tool, Tool::Mosaic | Tool::Blur) {
        return Ok(false);
    }
    // Selection tolerance permits hits in dash gaps so thin short dashes remain usable; actual rendering is unchanged.
    let cap = if matches!(
        stroke.tool,
        Tool::Brush | Tool::Highlighter | Tool::Polyline | Tool::Mosaic | Tool::Blur
    ) {
        D2D1_CAP_STYLE_ROUND
    } else {
        D2D1_CAP_STYLE_FLAT
    };
    let style = factory.CreateStrokeStyle(
        &D2D1_STROKE_STYLE_PROPERTIES {
            startCap: cap,
            endCap: cap,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            ..Default::default()
        },
        None,
    )?;
    Ok(geometry
        .StrokeContainsPoint(point, stroke.width + tolerance * 2.0, &style, None, flatten)?
        .as_bool())
}

fn convert(point: Point) -> D2D_POINT_2F {
    D2D_POINT_2F {
        x: point.x,
        y: point.y,
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "selection_tests.rs"]
mod tests;
