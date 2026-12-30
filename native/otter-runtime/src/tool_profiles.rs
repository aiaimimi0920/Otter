//! Tools own their numeric properties; color/fill are remembered by baseline tool families without leaking into other creation tools.
use crate::{editor::Tool, stroke_style::StrokeStyle};
#[path = "callout_profile.rs"]
pub mod callout_profile;
#[path = "tool_inpaint_profiles.rs"]
pub mod inpaint;
#[path = "tool_paint_profiles.rs"]
pub mod paint;
#[path = "tool_paint_reset.rs"]
pub mod reset;
#[path = "tool_profiles_wire.rs"]
pub mod wire;
pub use wire::SavedToolProfiles;

pub(crate) const STYLE_SLOT_COUNT: usize = 17;

#[derive(Clone)]
pub struct ToolProfiles {
    paint: paint::Profiles,
    serial_style: StrokeStyle,
    before_serial: Option<StrokeStyle>,
    before_callout: Option<StrokeStyle>,
    pub callout_style: callout_profile::CalloutProfile,
    serial_radius: u16,
    pub review_mark: Option<crate::editor::stamp::Mark>,
    blur_strength: f32,
    serial_font_family: String,
    pub text_font: crate::text_annotation::TextFont,
    pub shapes: crate::shape_options::ShapeOptions,
    styles: [StrokeStyle; STYLE_SLOT_COUNT],
    line_angle_snap: [bool; 2],
    brush_smoothing: u8,
    brush_highlighter: bool,
    pub effect_rect: bool,
    pub solid_redact: bool,
    solid_redact_width: f32,
    solid_redact_color: crate::stroke_style::Color,
    pub text_box: Option<crate::text_annotation::TextBox>,
    pub callout: bool,
    pub curved_callout: bool,
    pub text_align_h: crate::text_annotation::TextAlignH,
    pub text_align_v: crate::text_annotation::TextAlignV,
    paintbrush_smoothing: u8,
    pub spotlight_shape: Tool,
    pub lens: crate::editor::Lens,
    pub magic_eraser: inpaint::MagicEraserProfile,
    pub simplify: inpaint::SimplifyProfile,
}

impl Default for ToolProfiles {
    fn default() -> Self {
        let mut styles = [StrokeStyle::default(); STYLE_SLOT_COUNT];
        styles[14] = styles[14].with_width(20.0).unwrap();
        styles[11] = styles[11].with_width(16.0).unwrap();
        styles[12] = styles[12].with_width(28.0).unwrap();
        styles[13] = styles[13].with_width(28.0).unwrap();
        Self {
            paint: paint::Profiles::default(),
            serial_style: StrokeStyle::default()
                .with_fill(Some(crate::stroke_style::Color(0, 0, 0))),
            before_serial: None,
            before_callout: None,
            callout_style: Default::default(),
            serial_radius: 14,
            review_mark: None,
            blur_strength: 8.0,
            serial_font_family: "微软雅黑".into(),
            text_font: crate::text_annotation::TextFont::default(),
            shapes: crate::shape_options::ShapeOptions::default(),
            styles,
            line_angle_snap: [false; 2],
            brush_smoothing: 0,
            brush_highlighter: false,
            effect_rect: false,
            solid_redact: false,
            solid_redact_width: 28.0,
            solid_redact_color: crate::stroke_style::Color(0, 0, 0),
            text_box: None,
            callout: false,
            curved_callout: false,
            text_align_h: Default::default(),
            text_align_v: Default::default(),
            paintbrush_smoothing: 50,
            spotlight_shape: Tool::SpotRect,
            lens: crate::editor::Lens::default(),
            magic_eraser: Default::default(),
            simplify: Default::default(),
        }
    }
}

fn index(tool: Tool) -> Option<usize> {
    match tool {
        Tool::Brush => Some(0),
        Tool::Highlighter => Some(8),
        Tool::Bezier => Some(9),
        Tool::Polyline => Some(10),
        Tool::Paintbrush => Some(11),
        Tool::Mosaic => Some(12),
        Tool::Blur => Some(13),
        Tool::Eraser => Some(14),
        Tool::Line => Some(1),
        Tool::Arrow => Some(2),
        Tool::Rectangle => Some(3),
        Tool::RoundedRectangle => Some(4),
        Tool::Ellipse => Some(5),
        Tool::Triangle => Some(6),
        Tool::Polygon => Some(7),
        Tool::Magnifier => Some(15),
        Tool::SpotRounded => Some(16),
        Tool::Pan
        | Tool::Select
        | Tool::Text
        | Tool::Serial
        | Tool::MagicEraser
        | Tool::Simplify
        | Tool::SpotRect
        | Tool::SpotEllipse => None,
    }
}

impl ToolProfiles {
    pub fn brush_highlighter_enabled(&self) -> bool {
        self.brush_highlighter
    }
    pub fn toggle_brush_highlighter(&mut self) {
        self.brush_highlighter = !self.brush_highlighter;
    }
    pub fn remove_palette_color(
        &mut self,
        tool: Tool,
        current: StrokeStyle,
        color: crate::stroke_style::Color,
        alpha: u8,
    ) -> StrokeStyle {
        self.paint.remove(color, alpha);
        self.serial_style = reset::reset(self.serial_style, true, color, alpha);
        self.before_serial = self
            .before_serial
            .map(|s| reset::reset(s, false, color, alpha));
        for style in &mut self.styles {
            *style = reset::reset(*style, false, color, alpha);
        }
        reset::reset(current, tool == Tool::Serial, color, alpha)
    }
    pub fn blur_strength(&self) -> f32 {
        self.blur_strength
    }
    pub fn set_blur_strength(&mut self, value: f32) -> bool {
        if !value.is_finite() || !(2.0..=64.0).contains(&value) {
            return false;
        }
        self.blur_strength = value;
        true
    }
    pub fn serial_font_family(&self) -> &str {
        &self.serial_font_family
    }
    pub fn set_serial_font_family(&mut self, family: &str) -> bool {
        if crate::text_annotation::TextFont::new(family, 16.0, false).is_none() {
            return false;
        }
        self.serial_font_family = family.to_owned();
        true
    }
    pub fn serial_radius(&self) -> u16 {
        self.serial_radius
    }
    pub fn set_serial_radius(&mut self, radius: u16) -> bool {
        if !(8..=999).contains(&radius) {
            return false;
        }
        self.serial_radius = radius;
        true
    }
    pub fn smoothing(&self, tool: Tool) -> u8 {
        if tool == Tool::Paintbrush {
            self.paintbrush_smoothing
        } else {
            self.brush_smoothing
        }
    }
    pub fn set_smoothing(&mut self, tool: Tool, value: u8) -> bool {
        if value > 100 {
            return false;
        }
        match tool {
            Tool::Brush => self.brush_smoothing = value,
            Tool::Paintbrush => self.paintbrush_smoothing = value,
            _ => return false,
        }
        true
    }
    pub fn cycle_smoothing(&mut self, tool: Tool) {
        if tool == Tool::Paintbrush {
            self.paintbrush_smoothing = (self.paintbrush_smoothing + 25) % 125;
        } else if tool == Tool::Brush {
            self.cycle_brush_smoothing();
        }
    }
    pub fn brush_smoothing(&self) -> u8 {
        self.brush_smoothing
    }
    pub fn cycle_brush_smoothing(&mut self) {
        self.brush_smoothing = (self.brush_smoothing + 25) % 125;
    }
    pub fn angle_snap(&self, tool: Tool) -> bool {
        match tool {
            Tool::Line => self.line_angle_snap[0],
            Tool::Arrow => self.line_angle_snap[1],
            _ => false,
        }
    }

    pub fn toggle_angle_snap(&mut self, tool: Tool) -> bool {
        let slot = match tool {
            Tool::Line => 0,
            Tool::Arrow => 1,
            _ => return false,
        };
        self.line_angle_snap[slot] = !self.line_angle_snap[slot];
        true
    }

    pub fn switch(&mut self, previous: Tool, next: Tool, current: StrokeStyle) -> StrokeStyle {
        let current = self.leave_peer_submode(previous, current);
        let properties = self.switch_properties(previous, next, current);
        self.paint.switch(previous, next, current, properties)
    }

    pub fn switch_solid_redact(&mut self, previous: Tool, current: StrokeStyle) -> StrokeStyle {
        if previous == Tool::Mosaic && self.solid_redact {
            return current;
        }
        let base = if previous == Tool::Mosaic {
            self.styles[12] = current.with_solid_mask(None);
            current
        } else {
            self.switch(previous, Tool::Mosaic, current)
        };
        self.solid_redact = true;
        base.with_width_value(self.solid_redact_width)
            .unwrap_or(base)
            .with_solid_mask(Some(self.solid_redact_color))
    }

    pub fn switch_callout(&mut self, previous: Tool, current: StrokeStyle) -> StrokeStyle {
        if previous == Tool::Text && self.callout {
            return current;
        }
        let base = if previous == Tool::Text {
            current
        } else {
            self.switch(previous, Tool::Text, current)
        };
        self.before_callout = Some(base);
        self.callout = true;
        if self.text_box.is_none() {
            self.text_box = crate::text_annotation::TextBox::new(180.0, 8.0);
        }
        self.callout_style.to_style(base)
    }

    fn leave_peer_submode(&mut self, previous: Tool, current: StrokeStyle) -> StrokeStyle {
        if previous == Tool::Mosaic && self.solid_redact {
            self.solid_redact_width = current.width();
            if let Some(rgb) = current.solid_mask() {
                self.solid_redact_color = rgb;
            }
            self.solid_redact = false;
            return self.styles[12];
        }
        if previous == Tool::Text && self.callout {
            self.callout_style.record_from_style(current);
            self.callout = false;
            self.text_box = None;
            return self.before_callout.take().unwrap_or(current);
        }
        current
    }

    fn switch_properties(
        &mut self,
        previous: Tool,
        next: Tool,
        current: StrokeStyle,
    ) -> StrokeStyle {
        if previous == next {
            // A real submode exit has already restored its saved peer style.
            return current;
        }
        let current = if previous == Tool::Serial {
            self.serial_style = current;
            self.before_serial.take().unwrap_or(current)
        } else {
            current
        };
        if next == Tool::Serial {
            if let Some(index) = index(previous) {
                self.styles[index] = current;
            }
            self.before_serial = Some(current);
            return self.serial_style;
        }
        if let Some(index) = index(previous) {
            self.styles[index] = current;
        }
        let Some(index) = index(next) else {
            return current;
        };
        self.apply_stored_metric(next, self.styles[index], current)
    }

    pub(super) fn apply_stored_metric(
        &self,
        next: Tool,
        stored: StrokeStyle,
        current: StrokeStyle,
    ) -> StrokeStyle {
        // All stored values come from validated StrokeStyle; restoration cannot fail or silently truncate.
        let mut result = current.with_width_value(stored.width()).unwrap();
        result = result.with_arrow(stored.arrow());
        if next == Tool::Polyline {
            result = result.with_opacity(1.0).unwrap();
        }
        if matches!(next, Tool::Brush | Tool::Paintbrush) {
            result = result.with_opacity(stored.opacity()).unwrap();
        }
        if next == Tool::Highlighter {
            // The independent highlighter defaults to the full 35% wash, without inheriting ordinary pen opacity.
            result = result.with_opacity(1.0).unwrap();
        }
        if matches!(
            next,
            Tool::Rectangle
                | Tool::RoundedRectangle
                | Tool::Triangle
                | Tool::Polygon
                | Tool::Magnifier
                | Tool::SpotRounded
        ) {
            result = result
                .with_corner_radius_value(stored.corner_radius())
                .unwrap();
        }
        result = result.with_dash(stored.dash());
        if next == Tool::Mosaic {
            result = result.with_mosaic_cell_value(stored.mosaic_cell()).unwrap();
            result = result
                .with_mosaic_mode(stored.mosaic_mode())
                .with_solid_mask(None);
        }
        if next == Tool::Polygon {
            result = result.with_sides(stored.sides());
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn serial_font_is_independent_and_invalid_values_preserve_previous_family() {
        let mut profiles = ToolProfiles::default();
        let ordinary = profiles.text_font.clone();
        assert!(profiles.set_serial_font_family("Segoe UI"));
        for value in ["", " \t ", "bad\0font", "bad\nfont"] {
            assert!(!profiles.set_serial_font_family(value));
        }
        assert!(!profiles.set_serial_font_family(&"字".repeat(65)));
        assert_eq!(profiles.serial_font_family(), "Segoe UI");
        assert_eq!(profiles.text_font, ordinary);
        assert_eq!(profiles.serial_radius(), 14);
    }
    #[test]
    fn serial_profile_owns_colors_and_restores_previous_tool_style() {
        use crate::stroke_style::Color;
        let mut profiles = ToolProfiles::default();
        let brush = StrokeStyle::default()
            .with_width(9.0)
            .unwrap()
            .with_color(Color(1, 2, 3))
            .with_fill(None);
        let serial = profiles.switch(Tool::Brush, Tool::Serial, brush);
        assert_eq!(serial.fill(), Some(Color(0, 0, 0)));
        let serial = serial
            .with_color(Color(4, 5, 6))
            .with_fill(Some(Color(7, 8, 9)));
        assert!(profiles.set_serial_radius(30));
        assert!(!profiles.set_serial_radius(7));
        let restored = profiles.switch(Tool::Serial, Tool::Brush, serial);
        assert_eq!(restored, brush);
        let again = profiles.switch(Tool::Brush, Tool::Serial, restored);
        assert_eq!(again, serial);
        assert_eq!(profiles.serial_radius(), 30);
    }
    #[test]
    fn paintbrush_has_independent_baseline_width_opacity_and_smoothing() {
        let mut profiles = ToolProfiles::default();
        let paintbrush = profiles.switch(Tool::Pan, Tool::Paintbrush, StrokeStyle::default());
        assert_eq!(paintbrush.width(), 16.0);
        assert_eq!(profiles.smoothing(Tool::Paintbrush), 50);
        profiles.cycle_smoothing(Tool::Paintbrush);
        assert_eq!(profiles.smoothing(Tool::Paintbrush), 75);
        assert_eq!(profiles.smoothing(Tool::Brush), 0);
        let brush = profiles.switch(
            Tool::Paintbrush,
            Tool::Brush,
            paintbrush.with_opacity(0.5).unwrap(),
        );
        assert_eq!(brush.width(), 3.0);
        assert_eq!(brush.opacity(), 1.0);
        assert_eq!(
            profiles
                .switch(Tool::Brush, Tool::Paintbrush, brush)
                .opacity(),
            0.5
        );
    }
    #[test]
    fn curve_arrow_profile_does_not_leak_to_other_tools() {
        let mut profiles = ToolProfiles::default();
        let curve = StrokeStyle::default().with_arrow(true);
        let line = profiles.switch(Tool::Bezier, Tool::Line, curve);
        assert!(!line.arrow());
        assert!(profiles.switch(Tool::Line, Tool::Bezier, line).arrow());
    }
    #[test]
    fn angle_snap_is_owned_independently_by_line_and_arrow() {
        let mut profiles = ToolProfiles::default();
        assert!(!profiles.angle_snap(Tool::Line));
        assert!(!profiles.angle_snap(Tool::Arrow));
        assert!(profiles.toggle_angle_snap(Tool::Line));
        assert!(profiles.angle_snap(Tool::Line));
        assert!(!profiles.angle_snap(Tool::Arrow));
        assert!(!profiles.toggle_angle_snap(Tool::Rectangle));
        profiles.switch(Tool::Line, Tool::Arrow, StrokeStyle::default());
        profiles.switch(Tool::Arrow, Tool::Line, StrokeStyle::default());
        assert!(profiles.angle_snap(Tool::Line));
        assert!(profiles.toggle_angle_snap(Tool::Line));
        assert!(!profiles.angle_snap(Tool::Line));
    }
    use crate::stroke_style::{Color, DashPattern};
    #[test]
    fn every_supported_creation_tool_starts_with_baseline_defaults() {
        let mut profiles = ToolProfiles::default();
        let navigation_style = StrokeStyle::new(9.0, Color(1, 2, 3)).unwrap();
        for tool in [
            Tool::Brush,
            Tool::Highlighter,
            Tool::Line,
            Tool::Arrow,
            Tool::Bezier,
            Tool::Polyline,
            Tool::Rectangle,
            Tool::RoundedRectangle,
            Tool::Ellipse,
            Tool::Triangle,
            Tool::Polygon,
        ] {
            let style = profiles.switch(Tool::Pan, tool, navigation_style);
            assert_eq!(style, StrokeStyle::default(), "{tool:?}");
        }
    }
    #[test]
    fn switching_restores_owned_settings_and_independent_family_colors() {
        let mut profiles = ToolProfiles::default();
        let brush = StrokeStyle::new(20.0, Color(1, 2, 3))
            .unwrap()
            .with_opacity(0.25)
            .unwrap();
        let rectangle = profiles
            .switch(Tool::Brush, Tool::Rectangle, brush)
            .with_width(8.0)
            .unwrap()
            .with_corner_radius(30.0)
            .unwrap()
            .with_dash(DashPattern::DashDot)
            .with_color(Color(4, 5, 6))
            .with_fill(Some(Color(7, 8, 9)));
        let restored = profiles.switch(Tool::Rectangle, Tool::Brush, rectangle);
        assert_eq!(restored.width(), 20.0);
        assert_eq!(restored.opacity(), 0.25);
        assert_eq!(restored.color(), brush.color());
        assert_eq!(restored.fill(), brush.fill());
        let restored = profiles.switch(Tool::Brush, Tool::Rectangle, restored);
        assert_eq!(restored.width(), 8.0);
        assert_eq!(restored.corner_radius(), 30.0);
        assert_eq!(restored.dash(), DashPattern::DashDot);
        assert_eq!(restored.color(), Color(4, 5, 6));
        assert_eq!(restored.fill(), Some(Color(7, 8, 9)));
    }
    #[test]
    fn selection_and_pan_do_not_overwrite_creation_profiles() {
        let mut profiles = ToolProfiles::default();
        let line = StrokeStyle::default().with_width(9.0).unwrap();
        let selection = profiles.switch(Tool::Line, Tool::Select, line);
        let pan = profiles.switch(Tool::Select, Tool::Pan, selection.with_width(40.0).unwrap());
        assert_eq!(profiles.switch(Tool::Pan, Tool::Line, pan).width(), 9.0);
        assert_eq!(profiles.switch(Tool::Line, Tool::Line, line), line);
    }
    #[test]
    fn polygon_sides_are_not_replaced_by_other_shape_settings() {
        let mut profiles = ToolProfiles::default();
        let polygon = StrokeStyle::default().with_sides(9);
        let triangle = profiles
            .switch(Tool::Polygon, Tool::Triangle, polygon)
            .with_sides(4);
        assert_eq!(
            profiles
                .switch(Tool::Triangle, Tool::Polygon, triangle)
                .sides(),
            9
        );
    }
}
