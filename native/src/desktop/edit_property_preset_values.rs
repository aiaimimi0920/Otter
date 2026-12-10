//! Bridge the renderer/editor's tool defaults to the four profile wire banks.
use super::super::canvas::Canvas;
use crate::{
    editor::Tool,
    stroke_style::StrokeStyle,
    text_annotation::{TextAlignH, TextAlignV, TextBox, TextFont},
};
use otter_core::tool_style_presets::{Geometry, Redact, StylePresetSlot, Text};

pub(super) fn geometry(s: Geometry, base: StrokeStyle) -> StrokeStyle {
    s.paint
        .apply(base)
        .with_width_value(s.width)
        .unwrap()
        .with_corner_radius_value(s.radius)
        .unwrap()
        .with_dash(s.dash)
        .with_opacity(s.opacity)
        .unwrap()
        .with_arrow(s.arrow_mode)
}
pub(super) fn text_box(s: Text) -> Option<TextBox> {
    s.box_style
        .map(|[w, p, h]| TextBox::new(w, p).unwrap().with_min_height(h).unwrap())
}
pub(super) fn text_align(s: Text) -> (TextAlignH, TextAlignV) {
    (
        TextAlignH::ALL[s.align_h as usize],
        TextAlignV::ALL[s.align_v as usize],
    )
}
pub(super) fn redact(s: Redact, base: StrokeStyle, tool: Tool) -> StrokeStyle {
    base.with_width_value(s.width)
        .unwrap()
        .with_solid_mask((s.solid_redact && tool == Tool::Mosaic).then_some(s.solid_color))
}

/// When in Select mode, update the corresponding creation tool's baseline
/// via its real transition without taking selection or changing the active tool.
pub(super) fn update_profile(c: &mut Canvas, mut tool: Tool, bubble: bool, slot: StylePresetSlot) {
    // Arrow is always rendered with a head, regardless of its style flag.
    // Match the native Arrow property by switching to Line when disabling it.
    if matches!(slot, StylePresetSlot::Geometry(s) if !s.arrow_mode) && tool == Tool::Arrow {
        if c.tool == Tool::Arrow {
            c.select_tool(Tool::Line);
        }
        tool = Tool::Line;
    }
    let old = c.editor.style();
    let p = &mut c.tool_profiles;
    let selection = c.tool != tool || (tool == Tool::Text && p.callout != bubble);
    let original_box = p.text_box;
    let base = match slot {
        StylePresetSlot::Redact(s) if tool == Tool::Mosaic && s.solid_redact => {
            p.switch_solid_redact(c.tool, old)
        }
        StylePresetSlot::Redact(_) if c.tool == Tool::Mosaic && p.solid_redact => {
            p.switch(c.tool, tool, old)
        }
        _ if selection && bubble => p.switch_callout(c.tool, old),
        _ if selection => p.switch(c.tool, tool, old),
        _ => old,
    };
    let next = match slot {
        StylePresetSlot::Geometry(s) => {
            p.set_smoothing(tool, s.smoothing);
            if tool == Tool::Brush && p.brush_highlighter_enabled() != s.glow {
                p.toggle_brush_highlighter();
            }
            geometry(s, base)
        }
        StylePresetSlot::CalloutSerial(s) => {
            let painted = s
                .bubble
                .apply(base)
                .with_corner_radius_value(s.radius)
                .unwrap();
            p.callout_style.record_from_style(painted);
            p.callout_style.leader_color = s.leader_color;
            p.callout_style.leader_alpha = s.leader_alpha;
            p.curved_callout = s.curved_callout;
            p.set_serial_radius(s.serial_radius.round() as u16);
            p.remember_serial_preset_paint(s.serial_style);
            if tool == Tool::Serial {
                s.serial_style.apply(base)
            } else {
                painted
            }
        }
        StylePresetSlot::Text(s) => {
            p.text_font =
                TextFont::new(p.text_font.family(), s.font_size, s.bold).expect("creation font");
            p.text_box = text_box(s);
            (p.text_align_h, p.text_align_v) = text_align(s);
            s.paint
                .apply(base)
                .with_corner_radius_value(s.radius)
                .unwrap()
        }
        StylePresetSlot::Redact(s) => {
            p.effect_rect = s.effect_rect;
            p.solid_redact = s.solid_redact && tool == Tool::Mosaic;
            p.remember_redact_preset(s);
            if p.blur_strength() != s.blur_strength {
                c.blur_ready = None;
            }
            p.set_blur_strength(s.blur_strength);
            redact(s, base, tool)
        }
    };
    let active = if selection {
        p.switch(tool, c.tool, next);
        if bubble {
            // A transient trip through callout mode must not consume the free-text box.
            p.text_box = original_box;
        }
        old
    } else {
        next
    };
    c.editor.set_style(active);
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[test]
fn rectangle_profile_does_not_change_brush_glow_or_redaction_geometry() {
    use otter_core::tool_style_presets::{PresetFamily, ToolStylePresets};
    let mut canvas = Canvas::new(None).unwrap();
    canvas.tool_profiles.toggle_brush_highlighter();
    let slot = ToolStylePresets::default().slot(PresetFamily::StrokeAndShape, 0);
    update_profile(&mut canvas, Tool::Rectangle, false, slot);
    assert!(canvas.tool_profiles.brush_highlighter_enabled());
    assert!(!canvas.tool_profiles.effect_rect);
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[test]
fn arrow_creation_preset_without_head_uses_the_line_tool() {
    use otter_core::tool_style_presets::{PresetFamily, ToolStylePresets};
    let mut canvas = Canvas::new(None).unwrap();
    canvas.select_tool(Tool::Arrow);
    let slot = ToolStylePresets::default().slot(PresetFamily::StrokeAndShape, 2);
    assert!(matches!(slot, StylePresetSlot::Geometry(s) if !s.arrow_mode));
    update_profile(&mut canvas, Tool::Arrow, false, slot);
    assert_eq!(canvas.tool, Tool::Line);
    assert!(!canvas.editor.style().arrow());
    assert_eq!(canvas.editor.style().width(), 2.);
}
