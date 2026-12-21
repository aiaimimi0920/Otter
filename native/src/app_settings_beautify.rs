//! An absent template is the standalone export default; only an explicit action changes it.
use super::Document;
use serde::Serialize;

const KEY: &str = "exportBeautifyDefault";
// Keep the legacy deny_unknown template readable by older builds.
const BALANCE: &str = "exportBeautifyAutoBalance";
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
#[derive(Serialize)]
struct Stored {
    remembered: bool,
    template: Option<BeautifySavedTemplate>,
}
otter_core::impl_json_object! {
    for Stored (deny_unknown) {
        req "remembered" => remembered: bool,
        def "template" => template: Option<BeautifySavedTemplate>,
    }
}
impl BeautifySavedTemplate {
    pub(super) fn validate(&self) -> Result<(), String> {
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
impl Document {
    pub fn export_beautify_default(&self) -> Result<Option<BeautifySavedTemplate>, String> {
        Ok(self.export_beautify_memory()?.map(|(template, _)| template))
    }
    pub fn export_beautify_memory(&self) -> Result<Option<(BeautifySavedTemplate, bool)>, String> {
        let balance = self
            .root
            .get(BALANCE)
            .map(|raw| serde_json::from_str::<bool>(raw.get()))
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or(false);
        let Some(raw) = self.root.get(KEY) else {
            return Ok(None);
        };
        let stored: Stored = serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
        if stored.remembered != stored.template.is_some() {
            return Err("Invalid saved export beautify presence".into());
        }
        if let Some(template) = &stored.template {
            template.validate()?;
        }
        Ok(stored.template.map(|t| (t, balance)))
    }
    #[cfg(test)]
    pub fn set_export_beautify_default(
        &mut self,
        template: Option<BeautifySavedTemplate>,
    ) -> Result<(), String> {
        self.set_export_beautify_memory(template.map(|t| (t, false)))
    }
    pub fn set_export_beautify_memory(
        &mut self,
        saved: Option<(BeautifySavedTemplate, bool)>,
    ) -> Result<(), String> {
        let (template, balance) = saved.unzip();
        if let Some(template) = &template {
            template.validate()?;
        }
        let value = Stored {
            remembered: template.is_some(),
            template,
        };
        let raw = super::raw_value(&value)?;
        if balance == Some(true) {
            otter_core::btree::raw_put(&mut self.root, BALANCE, super::raw_value(&true)?);
        } else {
            self.root.remove(BALANCE);
        }
        otter_core::btree::raw_put(&mut self.root, KEY, raw);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn beautify_explicit_memory_preserves_other_sections_and_is_opt_in() {
        let mut doc = Document::decode(br#"{"foreign":{"keep":123}}"#).unwrap();
        assert!(doc.export_beautify_default().unwrap().is_none());
        let bytes = doc.encode().unwrap();
        let template = BeautifySavedTemplate {
            enabled: true,
            background: "custom".into(),
            ratio: SavedRatio::Portrait,
            padding: 240,
            radius: 128,
            strength: 100,
            header: SavedHeader::Windows,
            colors: [[1, 2, 3], [253, 254, 255]],
        };
        assert_eq!(doc.encode().unwrap(), bytes);
        doc.set_export_beautify_default(Some(template.clone()))
            .unwrap();
        let mut reloaded = Document::decode(&doc.encode().unwrap()).unwrap();
        assert_eq!(
            reloaded.export_beautify_memory().unwrap(),
            Some((template.clone(), false))
        );
        reloaded
            .set_export_beautify_memory(Some((template.clone(), true)))
            .unwrap();
        let mut reloaded = Document::decode(&reloaded.encode().unwrap()).unwrap();
        assert_eq!(
            reloaded.export_beautify_memory().unwrap(),
            Some((template, true))
        );
        reloaded.set_export_beautify_default(None).unwrap();
        assert_eq!(reloaded.export_beautify_default().unwrap(), None);
        let root: serde_json::Value = serde_json::from_slice(&reloaded.encode().unwrap()).unwrap();
        assert_eq!(root[KEY], json!({"remembered":false,"template":null}));
        assert!(root.get(BALANCE).is_none());
        assert!(Document::decode(br#"{"exportBeautifyAutoBalance":"true"}"#).is_err());
        assert_eq!(root["foreign"], json!({"keep":123}));
    }

    #[test]
    fn beautify_explicit_memory_fails_closed_for_bad_templates() {
        let value = json!({"remembered":true,"template":{"enabled":true,"background":"adaptive",
            "ratio":"auto","padding":12,"radius":20,"strength":25,"header":"none","colors":[[0,0,0],[255,255,255]]}});
        for (key, invalid) in [
            ("background", json!("unknown")),
            ("ratio", json!("20:1")),
            ("padding", json!(241)),
            ("radius", json!(129)),
            ("strength", json!(101)),
            ("header", json!("other")),
            ("colors", json!([[0, 0, 0], [256, 255, 255]])),
        ] {
            let mut bad = value.clone();
            bad["template"][key] = invalid;
            assert!(
                Document::decode(&serde_json::to_vec(&json!({(KEY):bad})).unwrap()).is_err(),
                "{key}"
            );
        }
        assert!(Document::decode(
            br#"{"exportBeautifyDefault":{"remembered":true,"template":null}}"#
        )
        .is_err());
    }
}
