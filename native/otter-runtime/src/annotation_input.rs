//! Shared draft input for pinned images and the overlay board. The host owns
//! capture, tool changes, redraw and the single commit on pointer release.
use crate::{
    editor::{EditError, Editor, Lens, Tool},
    shape_options::ShapeOptions,
    stroke_style::Color,
    tool_profiles::ToolProfiles,
    viewport::Point,
};

#[path = "highlighter_ocr_snap.rs"]
pub mod highlighter_snap;
#[path = "redaction_ocr_snap.rs"]
pub mod redaction_snap;

pub type PreparedBlur = (
    crate::erase_layers::Layers,
    crate::blur_image::BlurImage,
    Option<crate::crop_geometry::Rect>,
    Option<crate::image_projection::Projection>,
);

#[derive(Clone, Copy)]
pub enum Surface<'a> {
    Image(Option<&'a PreparedBlur>),
    Board,
}

/// Caller has already resolved selection, path handles and special tools.
pub fn begin(
    editor: &mut Editor,
    profiles: &ToolProfiles,
    surface: Surface<'_>,
    tool: Tool,
    point: Point,
    time: f64,
) -> Result<bool, EditError> {
    let board = matches!(surface, Surface::Board);
    let style = editor.style();
    let tool = match tool {
        Tool::Line if board && style.arrow() => Tool::Arrow,
        Tool::Rectangle if style.corner_radius() > 0. => Tool::RoundedRectangle,
        tool => tool,
    };
    if board && tool == Tool::Mosaic && style.solid_mask().is_none() {
        editor.set_style(style.with_solid_mask(Some(style.color())));
    }
    let started = match tool {
        Tool::Serial => editor.begin_badge(
            point,
            profiles.serial_radius() as f32,
            profiles.serial_font_family(),
            style.fill().or_else(|| board.then_some(Color(18, 22, 29))),
            profiles.review_mark,
        )?,
        Tool::Blur => {
            let Surface::Image(Some((source, ready, frame, projection))) = surface else {
                return Ok(false);
            };
            // Neither a stale raster nor a blur from another crop may enter history.
            if ready.strength() != profiles.blur_strength()
                || *frame != editor.annotation_frame()
                || *projection != editor.raster_base_projection()
                || !editor
                    .layers()
                    .is_some_and(|layers| source.same_storage(layers))
            {
                return Ok(false);
            }
            editor.begin_blur(point, ready.clone())?
        }
        Tool::Brush if profiles.brush_highlighter_enabled() => {
            editor.begin_brush_highlighter(point)?
        }
        _ => editor.begin_timed(tool, point, time)?,
    };
    if started {
        if !board && tool == Tool::Magnifier {
            editor.set_draft_lens(Lens {
                offset: Point::default(),
                ..profiles.lens
            });
        }
        if profiles.effect_rect && matches!(tool, Tool::Blur | Tool::Mosaic) {
            editor.mark_effect_rect()?;
        }
    }
    Ok(started)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bounds {
    a: Point,
    b: Point,
}

impl Bounds {
    pub fn image(editor: &Editor, size: Point) -> Self {
        editor.annotation_frame().map_or(
            Self {
                a: Point::default(),
                b: size,
            },
            |r| Self {
                a: Point {
                    x: r.x as f32,
                    y: r.y as f32,
                },
                b: Point {
                    x: (r.x + r.width) as f32,
                    y: (r.y + r.height) as f32,
                },
            },
        )
    }
}

#[derive(Clone, Copy)]
pub struct Sample {
    point: Point,
    unconstrained: Point,
    size: Point,
}

impl Sample {
    /// Reject outside presses, but keep captured motion on the logical image.
    /// Shape constraints need the original direction before clipping to size.
    pub fn image(editor: &Editor, size: Point, p: Point, clamp: bool) -> Option<Self> {
        if !p.x.is_finite() || !p.y.is_finite() {
            return None;
        }
        let Bounds { a, b } = Bounds::image(editor, size);
        let point = Point {
            x: p.x.clamp(a.x, b.x),
            y: p.y.clamp(a.y, b.y),
        };
        (clamp || p == point).then_some(Self {
            point,
            unconstrained: p,
            size,
        })
    }

    pub fn board(point: Point) -> Self {
        Self {
            point,
            unconstrained: point,
            size: Point {
                x: 16384.,
                y: 16384.,
            },
        }
    }

    pub fn point(self) -> Point {
        self.point
    }

    pub fn extend(
        self,
        editor: &mut Editor,
        profiles: &ToolProfiles,
        shift: bool,
        control: bool,
        time: f64,
    ) -> Result<bool, EditError> {
        let Some(draft) = editor.draft() else {
            return Ok(false);
        };
        let start = draft.points[0];
        let endpoint = match draft.tool {
            Tool::Line | Tool::Arrow => crate::linear_constraint::configured_endpoint(
                start,
                self.point,
                shift,
                control,
                profiles.angle_snap(draft.tool),
            ),
            Tool::Brush | Tool::Highlighter | Tool::Paintbrush if shift => {
                crate::linear_constraint::endpoint(start, self.point, true, false)
            }
            tool if ShapeOptions::supports(tool) => {
                profiles
                    .shapes
                    .endpoint(tool, start, self.unconstrained, self.size, shift, control)
            }
            _ => self.point,
        };
        // Brush speed uses the unsnapped sample even during a Shift refresh.
        editor.extend_timed(endpoint, shift, time, self.point)
    }
}

#[cfg(test)]
#[path = "annotation_input_tests.rs"]
mod tests;
