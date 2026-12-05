//! Independent Callout Bubble style profile (fill, text color, leader/arrowhead color, corner radius) separate from plain Text.
use crate::stroke_style::{Color, PaintAlpha, StrokeStyle};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CalloutProfile {
    pub fill: Option<Color>,
    pub fill_alpha: f32,
    pub text_color: Color,
    pub text_alpha: f32,
    pub leader_color: Color,
    pub leader_alpha: f32,
    pub corner_radius: f32,
}

impl Default for CalloutProfile {
    fn default() -> Self {
        Self {
            fill: Some(Color(24, 24, 27)),
            fill_alpha: 1.0,
            text_color: Color(247, 248, 239),
            text_alpha: 1.0,
            leader_color: Color(239, 68, 68),
            leader_alpha: 1.0,
            corner_radius: 6.0,
        }
    }
}

impl CalloutProfile {
    pub fn to_style(self, base: StrokeStyle) -> StrokeStyle {
        let alpha = PaintAlpha::new(self.text_alpha, self.fill_alpha).unwrap_or_default();
        base.with_color(self.text_color)
            .with_fill(self.fill)
            .with_paint_alpha(alpha)
            .with_corner_radius_value(self.corner_radius)
            .unwrap_or(base)
    }

    pub fn record_from_style(&mut self, style: StrokeStyle) {
        self.fill = style.fill();
        self.fill_alpha = style.paint_alpha().fill();
        self.text_color = style.color();
        self.text_alpha = style.paint_alpha().stroke();
        self.corner_radius = style.corner_radius();
    }
}
