//! Baseline color slots are shared by tool family; selected-object styles do not enter creation defaults, and color opacity restores with the slot.
use crate::{
    editor::Tool,
    stroke_style::{Color, PaintAlpha, StrokeStyle},
};

#[derive(Clone, Copy)]
struct Paint {
    color: Color,
    fill: Option<Color>,
    alpha: PaintAlpha,
}
impl From<StrokeStyle> for Paint {
    fn from(style: StrokeStyle) -> Self {
        Self {
            color: style.color(),
            fill: style.fill(),
            alpha: style.paint_alpha(),
        }
    }
}
#[derive(Clone)]
pub(super) struct Profiles([Paint; 8]);
impl Default for Profiles {
    fn default() -> Self {
        Self([StrokeStyle::default().into(); 8])
    }
}
fn slot(tool: Tool) -> Option<usize> {
    Some(match tool {
        Tool::Rectangle | Tool::RoundedRectangle => 0,
        Tool::Ellipse => 1,
        Tool::Triangle => 2,
        Tool::Polygon => 3,
        Tool::Line | Tool::Arrow | Tool::Bezier | Tool::Polyline => 4,
        Tool::Brush | Tool::Paintbrush | Tool::Highlighter => 5,
        Tool::Text => 6,
        Tool::Magnifier => 7,
        // Sequence labels already have separate foreground/fill configuration; navigation and pixel effects do not own these color slots.
        _ => return None,
    })
}
impl Profiles {
    pub(super) fn record_tool(&mut self, tool: Tool, current: StrokeStyle) {
        if let Some(s) = slot(tool) {
            self.0[s] = current.into();
        }
    }
    pub(super) fn apply_tool(&self, tool: Tool, base: StrokeStyle) -> StrokeStyle {
        let Some(s) = slot(tool) else {
            return base;
        };
        let p = self.0[s];
        base.with_color(p.color)
            .with_fill(p.fill)
            .with_paint_alpha(p.alpha)
    }
    pub(super) fn capture_wire(&self) -> [otter_core::tool_style_presets::Paint; 8] {
        std::array::from_fn(|i| {
            let p = self.0[i];
            otter_core::tool_style_presets::Paint {
                color: p.color,
                fill: p.fill,
                stroke_alpha: p.alpha.stroke(),
                fill_alpha: p.alpha.fill(),
            }
        })
    }
    pub(super) fn apply_wire(
        &mut self,
        slots: &[otter_core::tool_style_presets::Paint; 8],
    ) -> Result<(), &'static str> {
        let mut next = self.0;
        for (dst, src) in next.iter_mut().zip(slots.iter()) {
            let alpha = PaintAlpha::new(src.stroke_alpha, src.fill_alpha)
                .ok_or("Invalid tool paint alpha")?;
            *dst = Paint {
                color: src.color,
                fill: src.fill,
                alpha,
            };
        }
        self.0 = next;
        Ok(())
    }
    pub(super) fn remove(&mut self, color: Color, alpha: u8) {
        for paint in &mut self.0 {
            *paint = super::reset::reset(
                StrokeStyle::default()
                    .with_color(paint.color)
                    .with_fill(paint.fill)
                    .with_paint_alpha(paint.alpha),
                false,
                color,
                alpha,
            )
            .into();
        }
    }
    pub(super) fn switch(
        &mut self,
        previous: Tool,
        next: Tool,
        current: StrokeStyle,
        properties: StrokeStyle,
    ) -> StrokeStyle {
        if previous == next {
            return properties;
        }
        if let Some(slot) = slot(previous) {
            self.0[slot] = current.into();
        }
        let Some(slot) = slot(next) else {
            return properties;
        };
        let paint = self.0[slot];
        properties
            .with_color(paint.color)
            .with_fill(paint.fill)
            .with_paint_alpha(paint.alpha)
    }
}

impl super::ToolProfiles {
    pub fn serial_preset_style(&self) -> StrokeStyle {
        self.serial_style
    }
    pub fn remember_serial_preset_paint(&mut self, paint: otter_core::tool_style_presets::Paint) {
        self.serial_style = paint.apply(self.serial_style);
    }
    pub fn redact_preset_color(&self) -> Color {
        self.solid_redact_color
    }
    pub fn remember_redact_preset(&mut self, preset: otter_core::tool_style_presets::Redact) {
        self.solid_redact_width = preset.width;
        self.solid_redact_color = preset.solid_color;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_profiles::ToolProfiles;
    #[test]
    fn families_restore_their_own_color_fill_and_alpha_through_navigation_and_serial() {
        let mut p = ToolProfiles::default();
        let rectangle = StrokeStyle::default()
            .with_color(Color(1, 2, 3))
            .with_fill(Some(Color(4, 5, 6)))
            .with_paint_alpha(PaintAlpha::new(0.3, 0.6).unwrap());
        let ellipse = p.switch(Tool::Rectangle, Tool::Ellipse, rectangle);
        assert_eq!(ellipse.color(), StrokeStyle::default().color());
        assert_eq!(ellipse.fill(), None);
        let text = p
            .switch(Tool::Ellipse, Tool::Text, ellipse)
            .with_color(Color(7, 8, 9));
        let select = p.switch(Tool::Text, Tool::Select, text);
        let pan = p.switch(Tool::Select, Tool::Pan, select);
        let restored = p.switch(Tool::Pan, Tool::RoundedRectangle, pan);
        assert_eq!(restored.color(), rectangle.color());
        assert_eq!(restored.fill(), rectangle.fill());
        assert_eq!(restored.paint_alpha(), rectangle.paint_alpha());
        let serial = p.switch(Tool::RoundedRectangle, Tool::Serial, restored);
        assert_eq!(serial.fill(), Some(Color(0, 0, 0)));
        assert_eq!(
            p.switch(Tool::Serial, Tool::Text, serial).color(),
            text.color()
        );
    }
    #[test]
    fn line_and_brush_variants_share_paint_but_keep_owned_tool_properties() {
        let mut p = ToolProfiles::default();
        let line = StrokeStyle::default()
            .with_color(Color(2, 3, 4))
            .with_width(7.0)
            .unwrap()
            .with_paint_alpha(PaintAlpha::new(0.2, 0.6).unwrap());
        let curve = p.switch(Tool::Line, Tool::Bezier, line);
        assert_eq!(curve.color(), line.color());
        assert_eq!(curve.paint_alpha(), line.paint_alpha());
        assert_eq!(curve.width(), 3.0);
        let brush = p
            .switch(Tool::Bezier, Tool::Brush, curve)
            .with_color(Color(9, 8, 7))
            .with_opacity(0.4)
            .unwrap();
        let paintbrush = p.switch(Tool::Brush, Tool::Paintbrush, brush);
        assert_eq!(paintbrush.color(), brush.color());
        assert_eq!(paintbrush.width(), 16.0);
        assert_eq!(paintbrush.opacity(), 1.0);
        let restored = p.switch(Tool::Paintbrush, Tool::Line, paintbrush);
        assert_eq!(restored.color(), line.color());
        assert_eq!(restored.paint_alpha(), line.paint_alpha());
        assert_eq!(restored.width(), 7.0);
    }

    #[test]
    fn reselecting_mosaic_preserves_settings_and_leaving_solid_restores_them() {
        let mut profiles = ToolProfiles::default();
        let mosaic = profiles
            .switch(Tool::Pan, Tool::Mosaic, StrokeStyle::default())
            .with_width(17.0)
            .unwrap()
            .with_mosaic_cell_value(24.0)
            .unwrap();
        assert_eq!(profiles.switch(Tool::Mosaic, Tool::Mosaic, mosaic), mosaic);
        let solid = profiles
            .switch_solid_redact(Tool::Mosaic, mosaic)
            .with_width(35.0)
            .unwrap()
            .with_solid_mask(Some(Color(12, 34, 56)));
        assert_eq!(profiles.switch(Tool::Mosaic, Tool::Mosaic, solid), mosaic);
        assert!(!profiles.solid_redact);
        let solid = profiles.switch_solid_redact(Tool::Mosaic, mosaic);
        assert_eq!(solid.width(), 35.0);
        assert_eq!(solid.solid_mask(), Some(Color(12, 34, 56)));
    }
}
