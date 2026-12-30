//! Validated wire snapshot for remembering every Pin sub-control's last-selected creation style
//! across tool switches, open/new Pins, and application restarts.
use super::{callout_profile::CalloutProfile, index, ToolProfiles, STYLE_SLOT_COUNT};
use crate::{
    editor::{stamp::Mark, LensShape, Tool},
    stroke_style::{Color, DashPattern, MosaicMode, PaintAlpha, StrokeStyle},
    text_annotation::{TextAlignH, TextAlignV, TextFont},
};
use otter_core::tool_style_presets::Paint;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedToolMetric {
    pub width: f32,
    pub corner_radius: f32,
    pub dash: DashPattern,
    pub opacity: f32,
    pub arrow: bool,
    pub sides: u8,
    pub mosaic_cell: f32,
    pub mosaic_mode: MosaicMode,
}
otter_core::impl_json_object! {
    for SavedToolMetric (allow_unknown) {
        req "width" => width: f32,
        req "cornerRadius" => corner_radius: f32,
        req "dash" => dash: DashPattern,
        req "opacity" => opacity: f32,
        req "arrow" => arrow: bool,
        req "sides" => sides: u8,
        req "mosaicCell" => mosaic_cell: f32,
        def "mosaicMode" => mosaic_mode: MosaicMode,
    }
}

impl SavedToolMetric {
    fn capture(s: StrokeStyle) -> Self {
        Self {
            width: s.width(),
            corner_radius: s.corner_radius(),
            dash: s.dash(),
            opacity: s.opacity(),
            arrow: s.arrow(),
            sides: s.sides(),
            mosaic_cell: s.mosaic_cell(),
            mosaic_mode: s.mosaic_mode(),
        }
    }

    fn apply(self, base: StrokeStyle) -> Result<StrokeStyle, &'static str> {
        if !(3..=12).contains(&self.sides) {
            return Err("Invalid polygon sides in saved tool profile");
        }
        Ok(base
            .with_width_value(self.width)
            .ok_or("Invalid stroke width in saved tool profile")?
            .with_corner_radius_value(self.corner_radius)
            .ok_or("Invalid corner radius in saved tool profile")?
            .with_dash(self.dash)
            .with_opacity(self.opacity)
            .ok_or("Invalid tool opacity in saved tool profile")?
            .with_arrow(self.arrow)
            .with_sides(self.sides)
            .with_mosaic_mode(self.mosaic_mode)
            .with_mosaic_cell_value(self.mosaic_cell)
            .ok_or("Invalid mosaic cell in saved tool profile")?)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedCallout {
    pub fill: Option<Color>,
    pub fill_alpha: f32,
    pub text_color: Color,
    pub text_alpha: f32,
    pub leader_color: Color,
    pub leader_alpha: f32,
    pub corner_radius: f32,
    pub curved: bool,
}
otter_core::impl_json_object! {
    for SavedCallout (allow_unknown) {
        def "fill" => fill: Option<Color>,
        req "fillAlpha" => fill_alpha: f32,
        req "textColor" => text_color: Color,
        req "textAlpha" => text_alpha: f32,
        req "leaderColor" => leader_color: Color,
        req "leaderAlpha" => leader_alpha: f32,
        req "cornerRadius" => corner_radius: f32,
        req "curved" => curved: bool,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedToolProfiles {
    pub paint: [Paint; 8],
    pub styles: Vec<SavedToolMetric>,
    pub serial_paint: Paint,
    pub serial_radius: u16,
    pub serial_font_family: String,
    pub review_mark: Option<String>,
    pub callout: SavedCallout,
    pub text_font_family: String,
    pub text_font_size: f32,
    pub text_font_bold: bool,
    pub text_align_h: String,
    pub text_align_v: String,
    pub shape_lock_aspect: bool,
    pub shape_step: u16,
    pub shape_ratio: String,
    pub line_angle_snap: [bool; 2],
    pub brush_smoothing: u8,
    pub paintbrush_smoothing: u8,
    pub brush_highlighter: bool,
    pub blur_strength: f32,
    pub effect_rect: bool,
    pub solid_redact_width: f32,
    pub solid_redact_color: Color,
    pub spotlight_shape: String,
    pub spotlight_percent: u8,
    pub lens_percent: u16,
    pub lens_shape: String,
    pub erase_annotations_only: bool,
    pub magic_auto_refill: bool,
}
otter_core::impl_json_object! {
    for SavedToolProfiles (allow_unknown) {
        req "paint" => paint: [Paint; 8],
        req "styles" => styles: Vec<SavedToolMetric>,
        req "serialPaint" => serial_paint: Paint,
        req "serialRadius" => serial_radius: u16,
        req "serialFontFamily" => serial_font_family: String,
        def "reviewMark" => review_mark: Option<String>,
        req "callout" => callout: SavedCallout,
        req "textFontFamily" => text_font_family: String,
        req "textFontSize" => text_font_size: f32,
        req "textFontBold" => text_font_bold: bool,
        req "textAlignH" => text_align_h: String,
        req "textAlignV" => text_align_v: String,
        req "shapeLockAspect" => shape_lock_aspect: bool,
        req "shapeStep" => shape_step: u16,
        req "shapeRatio" => shape_ratio: String,
        req "lineAngleSnap" => line_angle_snap: [bool; 2],
        req "brushSmoothing" => brush_smoothing: u8,
        req "paintbrushSmoothing" => paintbrush_smoothing: u8,
        req "brushHighlighter" => brush_highlighter: bool,
        req "blurStrength" => blur_strength: f32,
        req "effectRect" => effect_rect: bool,
        req "solidRedactWidth" => solid_redact_width: f32,
        req "solidRedactColor" => solid_redact_color: Color,
        req "spotlightShape" => spotlight_shape: String,
        req "spotlightPercent" => spotlight_percent: u8,
        req "lensPercent" => lens_percent: u16,
        req "lensShape" => lens_shape: String,
        req "eraseAnnotationsOnly" => erase_annotations_only: bool,
        def "magicAutoRefill" => magic_auto_refill: bool,
    }
}

impl Default for SavedToolProfiles {
    fn default() -> Self {
        Self::capture(&ToolProfiles::default(), false, 60)
    }
}

fn encode_mark(mark: Option<Mark>) -> Option<String> {
    mark.map(|m| {
        match m {
            Mark::Pass => "pass",
            Mark::Issue => "issue",
            Mark::Warning => "warning",
            Mark::Question => "question",
        }
        .to_owned()
    })
}

fn decode_mark(raw: Option<&str>) -> Result<Option<Mark>, &'static str> {
    match raw {
        None => Ok(None),
        Some("pass") => Ok(Some(Mark::Pass)),
        Some("issue") => Ok(Some(Mark::Issue)),
        Some("warning") => Ok(Some(Mark::Warning)),
        Some("question") => Ok(Some(Mark::Question)),
        Some(_) => Err("Invalid reviewMark in saved tool profile"),
    }
}

fn encode_spotlight_shape(tool: Tool) -> &'static str {
    match tool {
        Tool::SpotRounded => "rounded",
        Tool::SpotEllipse => "ellipse",
        _ => "rect",
    }
}

fn decode_spotlight_shape(raw: &str) -> Result<Tool, &'static str> {
    match raw {
        "rect" => Ok(Tool::SpotRect),
        "rounded" => Ok(Tool::SpotRounded),
        "ellipse" => Ok(Tool::SpotEllipse),
        _ => Err("Invalid spotlightShape in saved tool profile"),
    }
}

fn encode_lens_shape(shape: LensShape) -> &'static str {
    match shape {
        LensShape::Rect => "rect",
        LensShape::Rounded => "rounded",
        LensShape::Ellipse => "ellipse",
    }
}

fn decode_lens_shape(raw: &str) -> Result<LensShape, &'static str> {
    match raw {
        "rect" => Ok(LensShape::Rect),
        "rounded" => Ok(LensShape::Rounded),
        "ellipse" => Ok(LensShape::Ellipse),
        _ => Err("Invalid lensShape in saved tool profile"),
    }
}

impl SavedToolProfiles {
    pub fn capture(p: &ToolProfiles, erase_annotations_only: bool, spotlight_percent: u8) -> Self {
        let c = p.callout_style;
        Self {
            paint: p.paint.capture_wire(),
            styles: p
                .styles
                .iter()
                .copied()
                .map(SavedToolMetric::capture)
                .collect(),
            serial_paint: Paint::capture(p.serial_style),
            serial_radius: p.serial_radius,
            serial_font_family: p.serial_font_family.clone(),
            review_mark: encode_mark(p.review_mark),
            callout: SavedCallout {
                fill: c.fill,
                fill_alpha: c.fill_alpha,
                text_color: c.text_color,
                text_alpha: c.text_alpha,
                leader_color: c.leader_color,
                leader_alpha: c.leader_alpha,
                corner_radius: c.corner_radius,
                curved: p.curved_callout,
            },
            text_font_family: p.text_font.family().to_owned(),
            text_font_size: p.text_font.font_size(),
            text_font_bold: p.text_font.bold(),
            text_align_h: p.text_align_h.as_str().to_owned(),
            text_align_v: p.text_align_v.as_str().to_owned(),
            shape_lock_aspect: p.shapes.lock_aspect,
            shape_step: p.shapes.step(),
            shape_ratio: p.shapes.ratio_label().to_owned(),
            line_angle_snap: p.line_angle_snap,
            brush_smoothing: p.brush_smoothing,
            paintbrush_smoothing: p.paintbrush_smoothing,
            brush_highlighter: p.brush_highlighter,
            blur_strength: p.blur_strength,
            effect_rect: p.effect_rect,
            solid_redact_width: p.solid_redact_width,
            solid_redact_color: p.solid_redact_color,
            spotlight_shape: encode_spotlight_shape(p.spotlight_shape).to_owned(),
            spotlight_percent: spotlight_percent.min(90),
            lens_percent: p.lens.percent,
            lens_shape: encode_lens_shape(p.lens.shape).to_owned(),
            erase_annotations_only,
            magic_auto_refill: p.magic_eraser.auto_refill,
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        let mut probe = ToolProfiles::default();
        self.apply_to(&mut probe)
    }

    pub fn apply_to(&self, target: &mut ToolProfiles) -> Result<(), &'static str> {
        if self.styles.len() < 15 || self.styles.len() > STYLE_SLOT_COUNT {
            return Err("Invalid saved tool metric count");
        }
        if self.spotlight_percent > 90 {
            return Err("Invalid spotlightPercent in saved tool profile");
        }
        if !(150..=800).contains(&self.lens_percent) {
            return Err("Invalid lensPercent in saved tool profile");
        }
        if !self.solid_redact_width.is_finite() || !(4.0..=200.0).contains(&self.solid_redact_width)
        {
            return Err("Invalid solidRedactWidth in saved tool profile");
        }
        PaintAlpha::new(self.serial_paint.stroke_alpha, self.serial_paint.fill_alpha)
            .ok_or("Invalid serialPaint alpha in saved tool profile")?;
        PaintAlpha::new(self.callout.text_alpha, self.callout.fill_alpha)
            .ok_or("Invalid callout text/fill alpha in saved tool profile")?;
        if !self.callout.leader_alpha.is_finite()
            || !(0.0..=1.0).contains(&self.callout.leader_alpha)
        {
            return Err("Invalid callout leaderAlpha in saved tool profile");
        }
        if !self.callout.corner_radius.is_finite()
            || !(0.0..=999.0).contains(&self.callout.corner_radius)
        {
            return Err("Invalid callout cornerRadius in saved tool profile");
        }

        let mut next = target.clone();
        next.paint.apply_wire(&self.paint)?;
        let defaults = ToolProfiles::default();
        for i in 0..STYLE_SLOT_COUNT {
            next.styles[i] = match self.styles.get(i) {
                Some(m) => m.apply(defaults.styles[i])?,
                None => defaults.styles[i],
            };
        }
        next.serial_style = self.serial_paint.apply(next.serial_style);
        if !next.set_serial_radius(self.serial_radius) {
            return Err("Invalid serialRadius in saved tool profile");
        }
        if !next.set_serial_font_family(&self.serial_font_family) {
            return Err("Invalid serialFontFamily in saved tool profile");
        }
        next.review_mark = decode_mark(self.review_mark.as_deref())?;
        next.callout_style = CalloutProfile {
            fill: self.callout.fill,
            fill_alpha: self.callout.fill_alpha,
            text_color: self.callout.text_color,
            text_alpha: self.callout.text_alpha,
            leader_color: self.callout.leader_color,
            leader_alpha: self.callout.leader_alpha,
            corner_radius: self.callout.corner_radius,
        };
        next.curved_callout = self.callout.curved;
        next.text_font = TextFont::new(
            &self.text_font_family,
            self.text_font_size,
            self.text_font_bold,
        )
        .ok_or("Invalid textFont in saved tool profile")?;
        next.text_align_h = TextAlignH::parse(&self.text_align_h)
            .ok_or("Invalid textAlignH in saved tool profile")?;
        next.text_align_v = TextAlignV::parse(&self.text_align_v)
            .ok_or("Invalid textAlignV in saved tool profile")?;
        if !next
            .shapes
            .restore_wire(self.shape_lock_aspect, self.shape_step, &self.shape_ratio)
        {
            return Err("Invalid shape options in saved tool profile");
        }
        next.line_angle_snap = self.line_angle_snap;
        if !next.set_smoothing(Tool::Brush, self.brush_smoothing)
            || !next.set_smoothing(Tool::Paintbrush, self.paintbrush_smoothing)
        {
            return Err("Invalid brush smoothing in saved tool profile");
        }
        next.brush_highlighter = self.brush_highlighter;
        if !next.set_blur_strength(self.blur_strength) {
            return Err("Invalid blurStrength in saved tool profile");
        }
        next.effect_rect = self.effect_rect;
        next.magic_eraser.auto_refill = self.magic_auto_refill;
        next.solid_redact_width = self.solid_redact_width;
        next.solid_redact_color = self.solid_redact_color;
        next.spotlight_shape = decode_spotlight_shape(&self.spotlight_shape)?;
        next.lens.percent = self.lens_percent;
        next.lens.shape = decode_lens_shape(&self.lens_shape)?;
        if let Some(before) = &mut next.before_callout {
            *before = next.paint.apply_tool(Tool::Text, *before);
        }
        *target = next;
        Ok(())
    }
}

impl ToolProfiles {
    /// Immediately records `current` into `tool`'s stored paint/property slot without waiting for
    /// a tool switch. Navigation tools (`Pan`, `Select`) never overwrite creation defaults.
    pub fn record_active(&mut self, tool: Tool, current: StrokeStyle) {
        if matches!(tool, Tool::Pan | Tool::Select) {
            return;
        }
        if tool == Tool::Mosaic && self.solid_redact {
            self.solid_redact_width = current.width();
            if let Some(rgb) = current.solid_mask() {
                self.solid_redact_color = rgb;
            }
            return;
        }
        if tool == Tool::Text && self.callout {
            self.callout_style.record_from_style(current);
            return;
        }
        if tool == Tool::Serial {
            self.serial_style = current;
            return;
        }
        if let Some(i) = index(tool) {
            self.styles[i] = current;
        }
        self.paint.record_tool(tool, current);
    }

    /// Reconstructs the creation `StrokeStyle` for the currently active `tool` after applying an
    /// updated `SavedToolProfiles` snapshot.
    pub fn active_style_for(&self, tool: Tool, fallback: StrokeStyle) -> StrokeStyle {
        if matches!(tool, Tool::Pan | Tool::Select) {
            return fallback;
        }
        if tool == Tool::Mosaic && self.solid_redact {
            return fallback
                .with_width_value(self.solid_redact_width)
                .unwrap_or(fallback)
                .with_solid_mask(Some(self.solid_redact_color));
        }
        if tool == Tool::Text && self.callout {
            return self.callout_style.to_style(fallback);
        }
        if tool == Tool::Serial {
            return self.serial_style;
        }
        let mut out = if let Some(i) = index(tool) {
            self.apply_stored_metric(tool, self.styles[i], fallback)
        } else {
            fallback
        };
        out = self.paint.apply_tool(tool, out);
        out
    }
}

#[cfg(test)]
#[path = "tool_profiles_wire_tests.rs"]
mod tests;
