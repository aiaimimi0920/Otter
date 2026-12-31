//! Saved frame values shared by settings and rendering. Profile keys and writes belong to the host.
use serde::Serialize;

pub const MAX_PADDING: i32 = 240;
pub const MAX_RADIUS: i32 = 128;
pub const MAX_STRENGTH: i32 = 100;
pub const BACKGROUNDS: [&str; 10] = [
    "adaptive",
    "sunset",
    "ocean",
    "violet",
    "mint",
    "slate",
    "white",
    "graphite",
    "transparent",
    "custom",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum SavedRatio {
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "16:9")]
    Landscape,
    #[serde(rename = "4:3")]
    Classic,
    #[serde(rename = "1:1")]
    Square,
    #[serde(rename = "9:16")]
    Portrait,
}
otter_core::impl_json_enum! {
    for SavedRatio {
        "auto" => Auto,
        "16:9" => Landscape,
        "4:3" => Classic,
        "1:1" => Square,
        "9:16" => Portrait,
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SavedHeader {
    None,
    Mac,
    Windows,
}
otter_core::impl_json_enum! {
    for SavedHeader { "none" => None, "mac" => Mac, "windows" => Windows }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BeautifySavedTemplate {
    pub enabled: bool,
    pub background: String,
    pub ratio: SavedRatio,
    pub padding: u32,
    pub radius: u32,
    pub strength: u8,
    pub header: SavedHeader,
    pub colors: [[u8; 3]; 2],
}
otter_core::impl_json_object! {
    for BeautifySavedTemplate (deny_unknown) {
        req "enabled" => enabled: bool,
        req "background" => background: String,
        req "ratio" => ratio: SavedRatio,
        req "padding" => padding: u32,
        req "radius" => radius: u32,
        req "strength" => strength: u8,
        req "header" => header: SavedHeader,
        req "colors" => colors: [[u8; 3]; 2],
    }
}

impl BeautifySavedTemplate {
    pub fn validate(&self) -> Result<(), String> {
        if !BACKGROUNDS.contains(&self.background.as_str())
            || self.padding > MAX_PADDING as u32
            || self.radius > MAX_RADIUS as u32
            || self.strength > MAX_STRENGTH as u8
        {
            return Err("Invalid saved export beautify template".into());
        }
        Ok(())
    }
}
