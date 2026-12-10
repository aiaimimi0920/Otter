//! Identify eligible creation and selection styles, without switching the active tool.
use super::Canvas;
use crate::editor::{Stroke, Tool};
use otter_core::tool_style_presets::{
    CalloutSerial, Geometry, Paint, PresetFamily, Redact, StylePresetSlot, Text,
};

fn family(tool: Tool, callout: bool) -> Option<PresetFamily> {
    use PresetFamily::*;
    Some(match tool {
        Tool::Rectangle
        | Tool::RoundedRectangle
        | Tool::Ellipse
        | Tool::Triangle
        | Tool::Polygon
        | Tool::Line
        | Tool::Arrow
        | Tool::Polyline
        | Tool::Bezier
        | Tool::Brush
        | Tool::Paintbrush
        | Tool::Highlighter => StrokeAndShape,
        Tool::Text if callout => CalloutAndSerial,
        Tool::Serial => CalloutAndSerial,
        Tool::Text => Text,
        Tool::Mosaic | Tool::Blur => Redact,
        _ => return None,
    })
}
fn callout(s: &Stroke) -> bool {
    s.text
        .as_ref()
        .is_some_and(|t| t.callout().is_some() || t.leader_color().is_some())
}
pub(super) fn target(c: &Canvas) -> Option<(Tool, bool, PresetFamily)> {
    if c.crop_mode || c.minified.is_some() || c.ruler.enabled || c.inline_text_hidden.is_some() {
        return None;
    }
    let items = c.selected_indices_ref();
    let first = items.first().map(|&i| &c.editor.elements()[i]);
    let (tool, bubble) = first.map_or((c.tool, c.tool_profiles.callout), |s| (s.tool, callout(s)));
    let bank = family(tool, bubble)?;
    items
        .iter()
        .all(|&i| {
            let s = &c.editor.elements()[i];
            family(s.tool, callout(s)) == Some(bank)
        })
        .then_some((tool, bubble, bank))
}
pub(super) fn current(c: &Canvas, tool: Tool, bank: PresetFamily) -> StylePresetSlot {
    let selected = c
        .selected_indices_ref()
        .first()
        .map(|&i| &c.editor.elements()[i]);
    capture(c, tool, bank, selected)
}
pub(super) fn selection_matches(c: &Canvas, bank: PresetFamily, slot: StylePresetSlot) -> bool {
    c.selected_indices_ref().iter().skip(1).all(|&i| {
        let stroke = &c.editor.elements()[i];
        capture(c, stroke.tool, bank, Some(stroke)) == slot
    })
}
fn capture(c: &Canvas, tool: Tool, bank: PresetFamily, s: Option<&Stroke>) -> StylePresetSlot {
    let style = s.map_or(c.editor.style(), Stroke::style);
    let p = &c.tool_profiles;
    let t = s.and_then(|s| s.text.as_ref());
    let alpha = p.callout_style;
    let callout_style = alpha.to_style(style);
    let leader = t
        .and_then(|t| t.leader_color())
        .unwrap_or((alpha.leader_color, alpha.leader_alpha));
    let font = t.map_or(&p.text_font, |t| t.font());
    match bank {
        PresetFamily::StrokeAndShape => StylePresetSlot::Geometry(Geometry {
            paint: Paint::capture(style),
            width: style.width(),
            radius: style.corner_radius(),
            dash: style.dash(),
            opacity: style.opacity(),
            glow: tool == Tool::Highlighter
                || (tool == Tool::Brush && s.is_none() && p.brush_highlighter_enabled()),
            arrow_mode: tool == Tool::Arrow || style.arrow(),
            smoothing: if matches!(tool, Tool::Brush | Tool::Paintbrush) {
                p.smoothing(tool)
            } else {
                0
            },
        }),
        PresetFamily::CalloutAndSerial => {
            let bubble = if tool == Tool::Text {
                style
            } else {
                callout_style
            };
            let radius = s
                .filter(|s| s.tool == Tool::Serial && s.points.len() == 2)
                .map_or(p.serial_radius() as f32, |s| {
                    (s.points[1].x - s.points[0].x).abs() / 2.
                });
            StylePresetSlot::CalloutSerial(CalloutSerial {
                bubble: Paint::capture(bubble),
                leader_color: leader.0,
                leader_alpha: leader.1,
                radius: bubble.corner_radius(),
                curved_callout: t.map_or(p.curved_callout, |t| !t.curve().is_empty()),
                serial_style: Paint::capture(if tool == Tool::Serial {
                    style
                } else {
                    p.serial_preset_style()
                }),
                serial_radius: radius,
            })
        }
        PresetFamily::Text => StylePresetSlot::Text(Text {
            paint: Paint::capture(style),
            radius: style.corner_radius(),
            box_style: t
                .map_or(p.text_box, |t| t.geometry())
                .map(|b| [b.width(), b.padding(), b.min_height()]),
            font_size: font.font_size(),
            bold: font.bold(),
            align_h: t.map_or(p.text_align_h, |t| t.align_h()) as u8,
            align_v: t.map_or(p.text_align_v, |t| t.align_v()) as u8,
        }),
        PresetFamily::Redact => StylePresetSlot::Redact(Redact {
            solid_redact: style.solid_mask().is_some(),
            solid_color: style.solid_mask().unwrap_or(p.redact_preset_color()),
            blur_strength: s
                .and_then(|s| s.blur.as_ref())
                .map_or(p.blur_strength(), |b| b.strength()),
            effect_rect: s.map_or(p.effect_rect, |s| s.effect_rect),
            width: style.width(),
        }),
    }
}
