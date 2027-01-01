//! An absent template is the standalone export default; only an explicit action changes it.
use super::Document;
pub use otter_media::beautify_template::{
    BeautifySavedTemplate, SavedHeader, SavedRatio, BACKGROUNDS, MAX_PADDING, MAX_RADIUS,
    MAX_STRENGTH,
};
use serde::Serialize;

const KEY: &str = "exportBeautifyDefault";
// Keep the legacy deny_unknown template readable by older builds.
const BALANCE: &str = "exportBeautifyAutoBalance";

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
    #[cfg(any(test, feature = "test-support"))]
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
