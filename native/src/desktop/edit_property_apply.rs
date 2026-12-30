//! Fields modify only their own styles; single-selection fields affect selected objects without leaking into later creation defaults.
use super::*;
use crate::{
    editor::Tool,
    stroke_style::{Color, DashPattern, StrokeStyle},
    text_annotation::TextFont,
};
use windows::core::{Error, Result};
fn invalid() -> Error {
    Error::new(E_INVALIDARG, "Invalid edit property value")
}
fn number(raw: Option<&str>, min: i32, max: i32) -> Result<f32> {
    let v = raw
        .and_then(|s| s.parse::<i32>().ok())
        .filter(|v| (min..=max).contains(v))
        .ok_or_else(invalid)?;
    Ok(v as f32)
}
pub(in crate::desktop) fn restyle(c: &mut Canvas, index: Option<usize>, style: StrokeStyle) {
    if let Some(i) = index {
        if c.editor.restyle(i, style) {
            c.selected = Some((i, c.editor.revision()));
        }
    } else {
        c.editor.set_style(style);
    }
}
#[cfg(test)]
pub(super) fn color(c: &mut Canvas, fill: bool, color: Option<Color>) {
    let color = color
        .map(|Color(r, g, b)| neuro_mini_ui::Rgba::rgb(r, g, b))
        .unwrap_or(neuro_mini_ui::Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 0,
        });
    rgba(c, fill, color);
}
pub(in crate::desktop) fn rgba(c: &mut Canvas, fill: bool, color: neuro_mini_ui::Rgba) {
    let Some(v) = fields::view(c) else { return };
    let old = v.style.paint_alpha();
    let alpha = color.a as f32 / 255.0;
    let style = if fill {
        v.style
            .with_fill((color.a != 0).then_some(Color(color.r, color.g, color.b)))
            .with_paint_alpha(crate::stroke_style::PaintAlpha::new(old.stroke(), alpha).unwrap())
    } else {
        v.style
            .with_color(if color.a == 0 {
                v.style.color()
            } else {
                Color(color.r, color.g, color.b)
            })
            .with_paint_alpha(crate::stroke_style::PaintAlpha::new(alpha, old.fill()).unwrap())
    };
    if v.selected.is_none() && v.tool == Tool::Text && c.tool_profiles.callout {
        c.tool_profiles.callout_style.record_from_style(style);
    }
    restyle(c, v.selected, style);
}
pub(in crate::desktop) unsafe fn leader_rgba(
    c: &mut Canvas,
    color: neuro_mini_ui::Rgba,
) -> Result<()> {
    let Some(v) = fields::view(c) else {
        return Ok(());
    };
    let rgb = Color(color.r, color.g, color.b);
    let alpha = color.a as f32 / 255.0;
    if let Some(i) = v.selected {
        let Some(pending) = super::super::text_input::Pending::selected(c) else {
            return Ok(());
        };
        let Some(t) = pending.text() else {
            return Ok(());
        };
        let text = t
            .clone()
            .with_leader_color(Some((rgb, alpha)))
            .ok_or_else(invalid)?;
        let measured = super::super::annotation_text::measure(&text)?;
        pending.commit(c, text, measured)?;
        c.selected = Some((i, c.editor.revision()));
    } else {
        c.tool_profiles.callout_style.leader_color = rgb;
        c.tool_profiles.callout_style.leader_alpha = alpha;
    }
    Ok(())
}
pub(in crate::desktop) unsafe fn font(
    c: &mut Canvas,
    family: &str,
    size: Option<f32>,
) -> Result<()> {
    let Some(v) = fields::view(c) else {
        return Ok(());
    };
    if let Some(i) = v.selected {
        let Some(pending) = super::super::text_input::Pending::selected(c) else {
            return Ok(());
        };
        let t = pending.text().unwrap();
        let font =
            TextFont::new(family, size.unwrap_or(t.font_size()), t.bold()).ok_or_else(invalid)?;
        let text = t.with_font(font);
        let measured = super::super::annotation_text::measure(&text)?;
        pending.commit(c, text, measured)?;
        c.selected = Some((i, c.editor.revision()));
    } else if v.tool == Tool::Serial {
        if !c.tool_profiles.set_serial_font_family(family) {
            return Err(invalid());
        }
    } else if v.tool == Tool::Text {
        let font = &c.tool_profiles.text_font;
        c.tool_profiles.text_font =
            TextFont::new(family, size.unwrap_or(font.font_size()), font.bold())
                .ok_or_else(invalid)?;
    }
    Ok(())
}

pub(super) fn selected_blur_request(
    canvas: &Canvas,
    pending: Option<&crate::blur_job::Request>,
    raw: Option<&str>,
) -> Result<Option<crate::blur_job::Request>> {
    let strength = raw
        .and_then(|s| crate::desktop::numeric_style::Kind::BlurStrength.parse(s))
        .ok_or_else(invalid)?;
    Ok(crate::desktop::blur_selection::absolute(
        canvas, pending, strength,
    ))
}

/// Reuse the selected-image worker, which checks the source and selection before committing pixels.
pub(super) unsafe fn selected_blur(owner: HWND, state: &State, raw: Option<&str>) -> Result<()> {
    let request = selected_blur_request(
        &state.canvas.borrow(),
        state.blur_job.borrow().current_request(),
        raw,
    )?;
    if let Some(request) = request {
        crate::desktop::blur_input::submit(owner, state, request);
    }
    Ok(())
}

pub(in crate::desktop) unsafe fn value(c: &mut Canvas, id: u16, raw: Option<&str>) -> Result<()> {
    let Some(v) = fields::view(c) else {
        return Ok(());
    };
    if inpaint::apply(c, id, raw) {
        return Ok(());
    }
    let style = v.style;
    let tool = v.tool;
    let next = match id {
        REVIEW_MARK if tool == Tool::Serial && v.selected.is_none() => {
            c.tool_profiles.review_mark = match raw {
                Some(choice) => badge::decode_choice(choice).ok_or_else(invalid)?,
                None => crate::editor::stamp::Mark::next(c.tool_profiles.review_mark),
            };
            return Ok(());
        }
        SOLID_MASK if tool == Tool::Mosaic && v.selected.is_none() => {
            Some(style.with_solid_mask(if style.solid_mask().is_some() {
                None
            } else {
                Some(Color(0, 0, 0))
            }))
        }
        LENS_ZOOM if tool == Tool::Magnifier => {
            let percent = number(raw, 150, 800)? as u16;
            if let Some(i) = v.selected {
                c.editor.set_lens_zoom(i, percent).map_err(|_| invalid())?;
                c.selected = Some((i, c.editor.revision()));
            }
            if c.tool != Tool::Select {
                c.tool_profiles.lens.percent = percent;
            }
            return Ok(());
        }
        SHAPE if tool == Tool::Magnifier => {
            let shape = match raw.and_then(|s| s.parse::<usize>().ok()) {
                Some(0) => crate::editor::LensShape::Rect,
                Some(1) => crate::editor::LensShape::Rounded,
                Some(2) => crate::editor::LensShape::Ellipse,
                _ => return Err(invalid()),
            };
            if let Some(i) = v.selected {
                c.editor.set_lens_shape(i, shape).map_err(|_| invalid())?;
                c.selected = Some((i, c.editor.revision()));
            }
            if c.tool != Tool::Select {
                c.tool_profiles.lens.shape = shape;
            }
            return Ok(());
        }
        SHAPE if tool.spotlight() => {
            let next_tool = match raw.and_then(|s| s.parse::<usize>().ok()) {
                Some(0) => Tool::SpotRect,
                Some(1) => Tool::SpotRounded,
                Some(2) => Tool::SpotEllipse,
                _ => return Err(invalid()),
            };
            if c.tool.spotlight() {
                c.tool_profiles.spotlight_shape = next_tool;
                c.tool = next_tool;
            }
            if let Some(i) = v.selected {
                c.editor
                    .set_spotlight_shape(i, next_tool)
                    .map_err(|_| invalid())?;
                c.selected = Some((i, c.editor.revision()));
            }
            return Ok(());
        }
        SPOT_DENSITY if tool.spotlight() => {
            c.editor
                .set_spotlight_percent(number(raw, 0, 90)? as u8)
                .map_err(|_| invalid())?;
            if let Some(i) = v.selected {
                c.selected = Some((i, c.editor.revision()));
            }
            return Ok(());
        }
        EFFECT_RECT if matches!(tool, Tool::Mosaic | Tool::Blur) && v.selected.is_none() => {
            c.tool_profiles.effect_rect = !c.tool_profiles.effect_rect;
            return Ok(());
        }
        CALLOUT if tool == Tool::Text && v.selected.is_none() => {
            if c.tool_profiles.callout {
                c.select_tool(Tool::Text);
            } else {
                c.select_callout();
            }
            return Ok(());
        }
        CALLOUT_CURVE if tool == Tool::Text && v.selected.is_none() => {
            c.tool_profiles.curved_callout = !c.tool_profiles.curved_callout;
            return Ok(());
        }
        TEXT_ALIGN_H | TEXT_ALIGN_V if tool == Tool::Text => {
            if let Some(i) = v.selected {
                let Some(pending) = super::super::text_input::Pending::selected(c) else {
                    return Ok(());
                };
                let Some(t) = pending.text() else {
                    return Ok(());
                };
                let next_h = if id == TEXT_ALIGN_H {
                    match raw {
                        Some(s) => align::decode_h(s).ok_or_else(invalid)?,
                        None => t.align_h().next(),
                    }
                } else {
                    t.align_h()
                };
                let next_v = if id == TEXT_ALIGN_V {
                    match raw {
                        Some(s) => align::decode_v(s).ok_or_else(invalid)?,
                        None => t.align_v().next(),
                    }
                } else {
                    t.align_v()
                };
                let text = t.clone().with_alignment(next_h, next_v);
                let measured = super::super::annotation_text::measure(&text)?;
                pending.commit(c, text, measured)?;
                c.selected = Some((i, c.editor.revision()));
            } else if id == TEXT_ALIGN_H {
                c.tool_profiles.text_align_h = match raw {
                    Some(s) => align::decode_h(s).ok_or_else(invalid)?,
                    None => c.tool_profiles.text_align_h.next(),
                };
            } else {
                c.tool_profiles.text_align_v = match raw {
                    Some(s) => align::decode_v(s).ok_or_else(invalid)?,
                    None => c.tool_profiles.text_align_v.next(),
                };
            }
            return Ok(());
        }
        WIDTH
            if !v
                .selected
                .is_some_and(|i| c.editor.elements()[i].effect_rect) =>
        {
            let (min, max) = crate::desktop::numeric_style::Kind::width(tool).bounds();
            style.with_width_value(number(raw, min as i32, max as i32)?)
        }
        RADIUS => {
            let radius = number(raw, 0, 999)?;
            if let Some(i) = v
                .selected
                .filter(|_| matches!(tool, Tool::Rectangle | Tool::RoundedRectangle))
            {
                c.editor
                    .set_rectangle_radius(i, radius)
                    .map_err(|e| Error::new(E_FAIL, format!("Rectangle radius: {e:?}")))?;
                c.selected = Some((i, c.editor.revision()));
                return Ok(());
            }
            style.with_corner_radius_value(radius)
        }
        SIDES if tool == Tool::Polygon => Some(style.with_sides(number(raw, 3, 12)? as u8)),
        OPACITY => style.with_opacity(number(raw, 0, 100)? / 100.0),
        MOSAIC_MODE if tool == Tool::Mosaic && style.solid_mask().is_none() => {
            use crate::stroke_style::MosaicMode::*;
            Some(style.with_mosaic_mode(match style.mosaic_mode() {
                Pixelate => PrivacyGrid,
                PrivacyGrid => Pixelate,
            }))
        }
        CELL if tool == Tool::Mosaic && style.solid_mask().is_none() => {
            style.with_mosaic_cell_value(number(raw, 2, 64)?)
        }
        ARROW => {
            let enabled = !(tool == Tool::Arrow || style.arrow());
            if let Some(i) = v.selected {
                c.editor
                    .set_line_arrow(i, enabled)
                    .map_err(|e| Error::new(E_FAIL, format!("Arrow property: {e:?}")))?;
                c.selected = Some((i, c.editor.revision()));
                return Ok(());
            }
            if tool == Tool::Arrow {
                c.select_tool(Tool::Line);
            }
            Some(c.editor.style().with_arrow(enabled))
        }
        CONSTRAIN if v.selected.is_none() => {
            c.tool_profiles.shapes.lock_aspect = !c.tool_profiles.shapes.lock_aspect;
            return Ok(());
        }
        RATIO if v.selected.is_none() => {
            if let Some(raw) = raw {
                if !c.tool_profiles.shapes.set_ratio(raw) {
                    return Err(invalid());
                }
                c.tool_profiles.shapes.lock_aspect = true;
            } else {
                c.tool_profiles.shapes.lock_aspect = !c.tool_profiles.shapes.lock_aspect;
            }
            return Ok(());
        }
        STEP if v.selected.is_none() => {
            if !c.tool_profiles.shapes.set_step(raw.unwrap_or("")) {
                return Err(invalid());
            }
            return Ok(());
        }
        ANGLE if v.selected.is_none() => {
            c.tool_profiles.toggle_angle_snap(tool);
            return Ok(());
        }
        SMOOTH if v.selected.is_none() => {
            c.tool_profiles
                .set_smoothing(tool, number(raw, 0, 100)? as u8);
            return Ok(());
        }
        STRENGTH if tool == Tool::Blur && v.selected.is_none() => {
            c.tool_profiles.set_blur_strength(number(raw, 2, 64)?);
            c.blur_ready = None;
            return Ok(());
        }
        SERIAL_RADIUS => {
            let radius = number(raw, 8, 999)?;
            if let Some(i) = v.selected {
                let p = &c.editor.elements()[i].points;
                let current = (p[1].x - p[0].x).abs() / 2.0;
                c.editor
                    .resize(i, radius / current)
                    .map_err(|e| Error::new(E_FAIL, format!("Serial radius: {e:?}")))?;
                c.selected = Some((i, c.editor.revision()));
            } else {
                c.tool_profiles.set_serial_radius(radius as u16);
            }
            return Ok(());
        }
        SIZE => {
            let size = number(raw, 8, 999)?;
            let family = v
                .selected
                .and_then(|i| c.editor.elements()[i].text.as_ref())
                .map(|t| t.family())
                .unwrap_or(c.tool_profiles.text_font.family())
                .to_owned();
            font(c, &family, Some(size))?;
            return Ok(());
        }
        GLOW if matches!(tool, Tool::Brush | Tool::Highlighter) => {
            if let Some(i) = v.selected {
                c.editor
                    .set_brush_highlighter(i, tool == Tool::Brush)
                    .map_err(|e| Error::new(E_FAIL, format!("Brush highlighter: {e:?}")))?;
                c.selected = Some((i, c.editor.revision()));
            } else {
                c.tool_profiles.toggle_brush_highlighter();
            }
            return Ok(());
        }
        ONLY_MARKS if tool == Tool::Eraser => {
            c.erase_annotations_only = !c.erase_annotations_only;
            return Ok(());
        }
        DASH => {
            let dash = match raw {
                Some("0") => DashPattern::Solid,
                Some("1") => DashPattern::Dash,
                Some("2") => DashPattern::DashDot,
                _ => return Err(invalid()),
            };
            Some(style.with_dash(dash))
        }
        _ => return Err(invalid()),
    }
    .ok_or_else(invalid)?;
    restyle(c, v.selected, next);
    Ok(())
}
