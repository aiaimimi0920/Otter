//! The profile wire model has four independent, fixed-size banks. It does not depend on the editor.
use crate::stroke_style::{Color, DashPattern, PaintAlpha, StrokeStyle};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresetFamily {
    StrokeAndShape,
    CalloutAndSerial,
    Text,
    Redact,
}
pub const SLOT_COUNT: usize = 4;
const COLORS: [Color; SLOT_COUNT] = [
    Color(244, 63, 94),
    Color(16, 185, 129),
    Color(56, 189, 248),
    Color(245, 158, 11),
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Paint {
    pub color: Color,
    pub fill: Option<Color>,
    pub stroke_alpha: f32,
    pub fill_alpha: f32,
}
crate::impl_json_object! {
    for Paint (deny_unknown) {
        req "color" => color: Color,
        def "fill" => fill: Option<Color>,
        req "strokeAlpha" => stroke_alpha: f32,
        req "fillAlpha" => fill_alpha: f32,
    }
}
impl Paint {
    pub fn capture(style: StrokeStyle) -> Self {
        Self {
            color: style.color(),
            fill: style.fill(),
            stroke_alpha: style.paint_alpha().stroke(),
            fill_alpha: style.paint_alpha().fill(),
        }
    }
    pub fn apply(self, base: StrokeStyle) -> StrokeStyle {
        base.with_color(self.color)
            .with_fill(self.fill)
            .with_paint_alpha(
                PaintAlpha::new(self.stroke_alpha, self.fill_alpha)
                    .expect("validated preset opacity"),
            )
    }
    fn valid(self) -> bool {
        PaintAlpha::new(self.stroke_alpha, self.fill_alpha).is_some()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Geometry {
    pub paint: Paint,
    pub width: f32,
    pub radius: f32,
    pub dash: DashPattern,
    pub opacity: f32,
    pub glow: bool,
    pub arrow_mode: bool,
    pub smoothing: u8,
}
crate::impl_json_object! {
    for Geometry (deny_unknown) {
        req "paint" => paint: Paint,
        req "width" => width: f32,
        req "radius" => radius: f32,
        req "dash" => dash: DashPattern,
        req "opacity" => opacity: f32,
        req "glow" => glow: bool,
        req "arrowMode" => arrow_mode: bool,
        req "smoothing" => smoothing: u8,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalloutSerial {
    pub bubble: Paint,
    pub leader_color: Color,
    pub leader_alpha: f32,
    pub radius: f32,
    pub curved_callout: bool,
    pub serial_style: Paint,
    pub serial_radius: f32,
}
crate::impl_json_object! {
    for CalloutSerial (deny_unknown) {
        req "bubble" => bubble: Paint,
        req "leaderColor" => leader_color: Color,
        req "leaderAlpha" => leader_alpha: f32,
        req "radius" => radius: f32,
        req "curvedCallout" => curved_callout: bool,
        req "serialStyle" => serial_style: Paint,
        req "serialRadius" => serial_radius: f32,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Text {
    pub paint: Paint,
    pub radius: f32,
    pub box_style: Option<[f32; 3]>,
    pub font_size: f32,
    pub bold: bool,
    pub align_h: u8,
    pub align_v: u8,
}
crate::impl_json_object! {
    for Text (deny_unknown) {
        req "paint" => paint: Paint,
        req "radius" => radius: f32,
        def "boxStyle" => box_style: Option<[f32; 3]>,
        req "fontSize" => font_size: f32,
        req "bold" => bold: bool,
        req "alignH" => align_h: u8,
        req "alignV" => align_v: u8,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Redact {
    pub solid_redact: bool,
    pub solid_color: Color,
    pub blur_strength: f32,
    pub effect_rect: bool,
    pub width: f32,
}
crate::impl_json_object! {
    for Redact (deny_unknown) {
        req "solidRedact" => solid_redact: bool,
        req "solidColor" => solid_color: Color,
        req "blurStrength" => blur_strength: f32,
        req "effectRect" => effect_rect: bool,
        req "width" => width: f32,
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StylePresetSlot {
    Geometry(Geometry),
    CalloutSerial(CalloutSerial),
    Text(Text),
    Redact(Redact),
}
impl StylePresetSlot {
    pub fn valid(self) -> bool {
        let range = |v, low, high| v >= low && v <= high;
        match self {
            Self::Geometry(s) => {
                s.paint.valid()
                    && range(s.width, 0., 999.)
                    && range(s.radius, 0., 999.)
                    && range(s.opacity, 0., 1.)
                    && s.smoothing <= 100
            }
            Self::CalloutSerial(s) => {
                s.bubble.valid()
                    && s.serial_style.valid()
                    && range(s.leader_alpha, 0., 1.)
                    && range(s.radius, 0., 999.)
                    && range(s.serial_radius, 8., 999.)
            }
            Self::Text(s) => {
                s.paint.valid()
                    && range(s.radius, 0., 999.)
                    && range(s.font_size, 1., 999.)
                    && s.align_h < 3
                    && s.align_v < 3
                    && s.box_style.is_none_or(|[w, p, h]| {
                        range(w, 1., 1_000_000.)
                            && range(p, 0., 100_000.)
                            && range(h, 0., 1_000_000.)
                            && w - 2. * p >= 1.
                    })
            }
            Self::Redact(s) => range(s.blur_strength, 2., 64.) && range(s.width, 4., 200.),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ToolStylePresets(Banks);
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Banks {
    stroke_and_shape: [Geometry; SLOT_COUNT],
    callout_and_serial: [CalloutSerial; SLOT_COUNT],
    text: [Text; SLOT_COUNT],
    redact: [Redact; SLOT_COUNT],
}
crate::impl_json_object! {
    for Banks (deny_unknown) {
        req "strokeAndShape" => stroke_and_shape: [Geometry; SLOT_COUNT],
        req "calloutAndSerial" => callout_and_serial: [CalloutSerial; SLOT_COUNT],
        req "text" => text: [Text; SLOT_COUNT],
        req "redact" => redact: [Redact; SLOT_COUNT],
    }
}
impl<'de> Deserialize<'de> for ToolStylePresets {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let presets = Self(Banks::deserialize(deserializer)?);
        for family in [
            PresetFamily::StrokeAndShape,
            PresetFamily::CalloutAndSerial,
            PresetFamily::Text,
            PresetFamily::Redact,
        ] {
            if (0..SLOT_COUNT).any(|i| !presets.slot(family, i).valid()) {
                return Err(serde::de::Error::custom(
                    "Style preset parameter outside its family domain",
                ));
            }
        }
        Ok(presets)
    }
}
impl ToolStylePresets {
    pub fn slot(self, family: PresetFamily, i: usize) -> StylePresetSlot {
        match family {
            PresetFamily::StrokeAndShape => StylePresetSlot::Geometry(self.0.stroke_and_shape[i]),
            PresetFamily::CalloutAndSerial => {
                StylePresetSlot::CalloutSerial(self.0.callout_and_serial[i])
            }
            PresetFamily::Text => StylePresetSlot::Text(self.0.text[i]),
            PresetFamily::Redact => StylePresetSlot::Redact(self.0.redact[i]),
        }
    }
    pub fn overwrite(&mut self, i: usize, slot: StylePresetSlot) -> bool {
        if i >= SLOT_COUNT || !slot.valid() {
            return false;
        }
        match slot {
            StylePresetSlot::Geometry(s) => self.0.stroke_and_shape[i] = s,
            StylePresetSlot::CalloutSerial(s) => self.0.callout_and_serial[i] = s,
            StylePresetSlot::Text(s) => self.0.text[i] = s,
            StylePresetSlot::Redact(s) => self.0.redact[i] = s,
        }
        true
    }
}

#[path = "tool_style_preset_defaults.rs"]
mod defaults;
