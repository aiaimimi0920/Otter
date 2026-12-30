//! Field projections for baseline secondary bars; map business values to control presentation explicitly once.
use super::*;
use crate::{
    editor::Tool,
    stroke_style::{Color, StrokeStyle},
};
use neuro_mini_ui::{PropertyField as Field, PropertyKind as Kind};
pub(in crate::desktop) struct View {
    pub tool: Tool,
    pub selected: Option<usize>,
    pub style: StrokeStyle,
}
pub(in crate::desktop) fn view(c: &Canvas) -> Option<View> {
    if c.crop_mode || c.minified.is_some() {
        return None;
    }
    let selected = if c.tool == Tool::Select {
        Some(c.selected_index()?)
    } else if c.tool == Tool::Text {
        c.inline_text_hidden.filter(|&i| {
            c.editor
                .elements()
                .get(i)
                .is_some_and(|s| s.tool == Tool::Text)
        })
    } else if c.tool == Tool::Magnifier {
        c.selected_index().filter(|&i| {
            c.editor
                .elements()
                .get(i)
                .is_some_and(|s| s.tool == Tool::Magnifier)
        })
    } else {
        None
    };
    let (tool, style) = if let Some(index) = selected {
        let s = &c.editor.elements()[index];
        // Inpaint controls configure a future raster operation, not its committed pixels.
        if matches!(s.tool, Tool::MagicEraser | Tool::Simplify | Tool::Eraser) {
            return None;
        }
        (s.tool, s.style())
    } else {
        (c.tool, c.editor.style())
    };
    if matches!(tool, Tool::Pan | Tool::Select) {
        return None;
    }
    Some(View {
        tool,
        selected,
        style,
    })
}
#[path = "edit_property_controls.rs"]
mod controls;
#[cfg(test)]
pub(super) use controls::shape_button_icon;
pub(in crate::desktop) use controls::shape_icon;
use controls::{action, color, field, number, shape_dropdown};
#[cfg(test)]
pub(super) fn fields(c: &Canvas) -> Vec<Field> {
    fields_for(c, HWND::default())
}
pub(in crate::desktop) fn fields_for(c: &Canvas, panel: HWND) -> Vec<Field> {
    if c.ruler.enabled {
        return rulers::fields_for(c, panel);
    }
    if c.crop_mode && c.minified.is_none() {
        return crop::fields_for(c, panel);
    }
    if c.tool == Tool::Select && c.minified.is_none() && c.selected_indices_ref().len() > 1 {
        return multi::fields(c);
    }
    let Some(v) = view(c) else {
        return translation_hud::fields(c);
    };
    let style = v.style;
    let tool = v.tool;
    let selected = v.selected.map(|i| &c.editor.elements()[i]);
    let profiles = &c.tool_profiles;
    let stroke = || {
        color(
            STROKE,
            "edit-stroke-color",
            Some(style.color()),
            style.paint_alpha().stroke(),
            true,
        )
    };
    let fill = || {
        color(
            FILL,
            "edit-fill-color",
            style.fill(),
            style.paint_alpha().fill(),
            false,
        )
    };
    let width = |label| {
        let (min, max) = crate::desktop::numeric_style::Kind::width(tool).bounds();
        number(WIDTH, label, style.width(), min as i32, max as i32)
    };
    let opacity = || number(OPACITY, "common-opacity", style.opacity() * 100., 0, 100);
    let mut result = match tool {
        Tool::Magnifier => {
            let lens = v
                .selected
                .and_then(|i| c.editor.elements()[i].lens)
                .unwrap_or(c.tool_profiles.lens);
            let shape_index = match lens.shape {
                crate::editor::LensShape::Rect => 0,
                crate::editor::LensShape::Rounded => 1,
                crate::editor::LensShape::Ellipse => 2,
            };
            let mut f = vec![
                shape_dropdown(shape_index),
                stroke(),
                number(
                    LENS_ZOOM,
                    "tool-lens-zoom",
                    f32::from(lens.percent),
                    150,
                    800,
                ),
            ];
            if lens.shape == crate::editor::LensShape::Rounded {
                let radius = v.selected.map_or_else(
                    || style.corner_radius(),
                    |i| c.editor.elements()[i].corner_radius,
                );
                f.push(number(RADIUS, "edit-corner-radius", radius, 0, 999));
            }
            f
        }
        t if t.spotlight() => {
            let shape_index = match t {
                Tool::SpotRect => 0,
                Tool::SpotRounded => 1,
                _ => 2,
            };
            let mut f = vec![
                shape_dropdown(shape_index),
                number(
                    SPOT_DENSITY,
                    "tool-spot-density",
                    f32::from(c.editor.spotlight_percent()),
                    0,
                    90,
                ),
                number(
                    SPOT_BLUR,
                    "tool-spot-blur",
                    f32::from(c.editor.spotlight_blur_px()),
                    0,
                    48,
                ),
            ];
            if t == Tool::SpotRounded {
                let radius = v.selected.map_or_else(
                    || style.corner_radius(),
                    |i| c.editor.elements()[i].corner_radius,
                );
                f.push(number(RADIUS, "edit-corner-radius", radius, 0, 999));
            }
            f
        }
        Tool::Rectangle
        | Tool::RoundedRectangle
        | Tool::Ellipse
        | Tool::Triangle
        | Tool::Polygon => {
            let mut f = vec![fill(), stroke(), width("edit-line-width")];
            if tool != Tool::Ellipse {
                f.push(number(
                    RADIUS,
                    "edit-corner-radius",
                    style.corner_radius(),
                    0,
                    999,
                ));
            }
            f.push(dash::field(style.dash()));
            // Constraints and step size are drawing gestures, not properties of an existing shape.
            if selected.is_some() {
                f.push(opacity());
            } else if crate::shape_options::ShapeOptions::supports_ratio(tool) {
                f.push(field(
                    RATIO,
                    "edit-aspect-ratio",
                    Kind::Ratio {
                        value: profiles
                            .shapes
                            .ratio_label()
                            .replace('：', ":")
                            .split(':')
                            .map(str::trim)
                            .collect::<Vec<_>>()
                            .join(":"),
                        active: profiles.shapes.lock_aspect,
                    },
                ));
            } else {
                f.push(action(
                    CONSTRAIN,
                    "edit-regular-polygon",
                    "",
                    profiles.shapes.lock_aspect,
                ));
            }
            if selected.is_none() {
                f.push(number(
                    STEP,
                    "edit-step",
                    profiles.shapes.step() as f32,
                    0,
                    999,
                ));
            }
            if tool == Tool::Polygon {
                f.push(number(SIDES, "edit-sides", style.sides() as f32, 3, 12));
            }
            f
        }
        // Polyline is rendered as a continuous sampled path, without a dash pattern or arrow.
        Tool::Polyline if selected.is_some() => vec![stroke(), width("edit-line-width"), opacity()],
        Tool::Line | Tool::Arrow | Tool::Bezier | Tool::Polyline => {
            let mut f = vec![
                stroke(),
                width("edit-line-width"),
                dash::field(style.dash()),
                action(
                    ARROW,
                    "edit-arrow",
                    "",
                    tool == Tool::Arrow || style.arrow(),
                ),
            ];
            if selected.is_some() {
                f.push(opacity());
            } else if matches!(tool, Tool::Line | Tool::Arrow) {
                f.push(action(
                    ANGLE,
                    "edit-angle-snap",
                    "",
                    profiles.angle_snap(tool),
                ));
            }
            f
        }
        Tool::Brush | Tool::Paintbrush | Tool::Highlighter => {
            let mut f = vec![
                color(
                    STROKE,
                    "edit-brush-color",
                    Some(style.color()),
                    style.paint_alpha().stroke(),
                    false,
                ),
                width("edit-width"),
            ];
            if tool != Tool::Highlighter || selected.is_some() {
                f.push(opacity());
            }
            // Smoothing is baked into points at commit. Only ordinary brush paths support dashes.
            if selected.is_some() && tool == Tool::Brush {
                f.push(dash::field(style.dash()));
            } else if selected.is_none() && tool != Tool::Highlighter {
                f.push(number(
                    SMOOTH,
                    "edit-smoothing",
                    profiles.smoothing(tool) as f32,
                    0,
                    100,
                ));
            }
            if tool != Tool::Paintbrush {
                f.push(action(
                    GLOW,
                    "edit-highlighter",
                    "",
                    selected.map_or_else(
                        || profiles.brush_highlighter_enabled(),
                        |s| s.tool == Tool::Highlighter,
                    ),
                ));
            }
            f
        }
        Tool::Text | Tool::Serial => {
            let text = v
                .selected
                .and_then(|i| c.editor.elements()[i].text.as_ref());
            let font = text.map(|t| t.family()).unwrap_or_else(|| {
                if tool == Tool::Serial {
                    profiles.serial_font_family()
                } else {
                    profiles.text_font.family()
                }
            });
            let mut f = vec![fill()];
            f.push(color(
                STROKE,
                if tool == Tool::Serial {
                    "edit-number-color"
                } else {
                    "edit-text-color"
                },
                Some(style.color()),
                style.paint_alpha().stroke(),
                tool == Tool::Serial,
            ));
            let is_callout = tool == Tool::Text
                && text.map_or(profiles.callout, |t| {
                    t.callout().is_some() || t.leader_color().is_some()
                });
            if is_callout {
                let (lc, la) = text.and_then(|t| t.leader_color()).unwrap_or((
                    profiles.callout_style.leader_color,
                    profiles.callout_style.leader_alpha,
                ));
                f.push(color(LEADER_COLOR, "edit-leader-color", Some(lc), la, true));
            }
            let size = if tool == Tool::Serial {
                v.selected
                    .map(|i| {
                        let p = &c.editor.elements()[i].points;
                        (p[1].x - p[0].x).abs() / 2.0
                    })
                    .unwrap_or(profiles.serial_radius() as f32)
            } else {
                text.map_or(profiles.text_font.font_size(), |t| t.font_size())
            };
            f.push(number(
                if tool == Tool::Serial {
                    SERIAL_RADIUS
                } else {
                    SIZE
                },
                if tool == Tool::Serial {
                    "edit-radius"
                } else {
                    "edit-font-size"
                },
                size,
                8,
                999,
            ));
            f.push(action(FONT, "edit-font", font, false));
            if tool == Tool::Text
                && !is_callout
                && v.selected.is_none()
                && c.pinned
                && !c.live_pin
                && c.image.is_some()
            {
                f.push(action(
                    TEXT_SAMPLE,
                    "edit-text-sample",
                    "",
                    c.text_sample_armed,
                ));
            }
            if tool == Tool::Serial && v.selected.is_none() {
                f.push(badge::field(
                    profiles.review_mark,
                    badge::is_expanded(panel),
                ));
            }
            if tool == Tool::Text {
                if is_callout && v.selected.is_none() {
                    f.push(action(
                        CALLOUT_CURVE,
                        "edit-callout-curve-toggle",
                        "",
                        profiles.curved_callout,
                    ));
                }
                let align_h = text.map_or(profiles.text_align_h, |t| t.align_h());
                let align_v = text.map_or(profiles.text_align_v, |t| t.align_v());
                f.push(align::field_h(align_h, panel));
                f.push(align::field_v(align_v, panel));
            }
            f
        }
        Tool::Mosaic | Tool::Blur => {
            let mut f = Vec::with_capacity(3);
            if selected.is_none() {
                f.push(action(
                    EFFECT_RECT,
                    "edit-rect-mask",
                    "",
                    profiles.effect_rect,
                ));
            }
            // Rectangular redactions keep their four corners; brush width cannot change their footprint.
            if !selected.is_some_and(|s| s.effect_rect) {
                f.push(width("edit-brush-size"));
            }
            let solid = style.solid_mask();
            let parameter = if tool == Tool::Blur {
                let (strength, min) = match selected {
                    Some(s) => {
                        let Some(image) = s.blur.as_ref() else {
                            return f;
                        };
                        (image.strength(), 1)
                    }
                    None => (profiles.blur_strength(), 2),
                };
                number(STRENGTH, "edit-blur-strength", strength, min, 64)
            } else if solid.is_some() {
                color(SOLID_COLOR, "edit-solid-color", solid, 1., false)
            } else {
                number(CELL, "edit-mosaic-cell", style.mosaic_cell(), 2, 64)
            };
            f.push(parameter);
            if tool == Tool::Mosaic && solid.is_none() {
                let privacy = style.mosaic_mode() == crate::stroke_style::MosaicMode::PrivacyGrid;
                let label = if privacy {
                    "edit-mosaic-privacy"
                } else {
                    "edit-mosaic-pixelate"
                };
                f.push(action(MOSAIC_MODE, label, "", privacy));
            }
            f
        }
        Tool::Eraser => vec![
            width("edit-eraser-size"),
            action(
                ONLY_MARKS,
                "edit-erase-annotations",
                "",
                c.erase_annotations_only,
            ),
        ],
        Tool::MagicEraser | Tool::Simplify => inpaint::fields_for(c, tool),
        _ => Vec::new(),
    };
    // Ordinary text actions do not overlay icons; the theme lays out Dropdown icons, values, and expansion arrows.
    for f in &mut result {
        if matches!(f.kind,Kind::Action{ref value,..} if !value.is_empty()) {
            f.icon = None;
        }
    }
    result
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "edit_property_selection_tests.rs"]
mod selection_tests;
