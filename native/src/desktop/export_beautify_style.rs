//! Match baseline beautification presets/layout; unknown backgrounds default to sunset, and pixel budgets still constrain output dimensions.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::desktop) struct Settings {
    pub ratio: otter_core::beautify_layout::Ratio,
    pub header: Header,
    pub transparent: bool,
    pub adaptive: bool,
    pub auto_balance: bool,
    pub strength: f64,
    pub padding: u32,
    pub radius: f64,
    pub shadow: bool,
    pub shadow_sigma: f32,
    pub shadow_offset: u32,
    pub colors: ([u8; 3], [u8; 3]),
}
impl Settings {
    pub(in crate::desktop) fn from_template(
        t: &crate::app_settings_document::BeautifySavedTemplate,
        auto_balance: bool,
    ) -> Self {
        use crate::app_settings_document::{SavedHeader, SavedRatio};
        use otter_core::beautify_layout::Ratio;
        let raw_padding = f64::from(t.padding);
        let id = t.background.as_str();
        let colors = if id == "custom" {
            (t.colors[0], t.colors[1])
        } else {
            Self::preset_colors(id)
        };
        Self {
            ratio: match t.ratio {
                SavedRatio::Auto => Ratio::Auto,
                SavedRatio::Landscape => Ratio::Landscape,
                SavedRatio::Classic => Ratio::Classic,
                SavedRatio::Square => Ratio::Square,
                SavedRatio::Portrait => Ratio::Portrait,
            },
            header: match t.header {
                SavedHeader::None => Header::None,
                SavedHeader::Mac => Header::Mac,
                SavedHeader::Windows => Header::Windows,
            },
            transparent: id == "transparent",
            adaptive: id == "adaptive",
            auto_balance,
            strength: f64::from(t.strength) / 100.0,
            padding: t.padding,
            radius: f64::from(t.radius),
            shadow: t.strength > 0,
            shadow_sigma: ((raw_padding / 2.0).round().max(8.0) / 2.0) as f32,
            shadow_offset: (raw_padding / 4.0).round().max(4.0) as u32,
            colors,
        }
    }

    pub(in crate::desktop) fn read(edit: &serde_json::Value) -> Result<Option<Self>> {
        let value = &edit["beautify"];
        if value["enabled"].as_bool() != Some(true) {
            return Ok(None);
        }
        let raw_padding = value["padding"].as_f64().unwrap_or(0.0);
        let padding = raw_padding.max(0.0).round();
        if !padding.is_finite() || padding > 8192.0 {
            return Err(Error::new(
                E_INVALIDARG,
                "Beautify padding exceeds output limits",
            ));
        }
        let id = value["backgroundId"].as_str().unwrap_or("sunset");
        let colors = Self::preset_colors(id);
        Ok(Some(Self {
            ratio: Default::default(),
            header: Header::None,
            transparent: false,
            adaptive: id == "adaptive",
            auto_balance: value["autoBalance"].as_bool().unwrap_or(false),
            strength: 0.35,
            padding: padding as u32,
            radius: value["cornerRadius"].as_f64().unwrap_or(0.0).max(0.0),
            shadow: value["shadow"].as_bool().unwrap_or(false),
            shadow_sigma: ((raw_padding / 2.0).round().max(8.0) / 2.0) as f32,
            shadow_offset: (raw_padding / 4.0).round().max(4.0) as u32,
            colors,
        }))
    }

    pub(in crate::desktop) fn preset_colors(id: &str) -> ([u8; 3], [u8; 3]) {
        match id {
            "ocean" => ([33, 147, 176], [109, 213, 237]),
            "violet" => ([142, 45, 226], [74, 0, 224]),
            "mint" => ([17, 153, 142], [56, 239, 125]),
            "slate" => ([35, 37, 38], [65, 67, 69]),
            "white" => ([255; 3], [255; 3]),
            "graphite" => ([31, 41, 51], [31, 41, 51]),
            _ => ([255, 126, 95], [254, 180, 123]),
        }
    }
}
