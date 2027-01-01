//! Persist only tool preferences, never ruler geometry, source pixels or drafts.
use super::Document;
use otter_core::pixel_rulers::{Kind, Visibility};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct RulerOptions {
    pub kind: Kind,
    pub visibility: Visibility,
    pub single: bool,
}
otter_core::impl_json_object! {
    for RulerOptions (deny_unknown) {
        def "kind" => kind: Kind,
        def "visibility" => visibility: Visibility,
        def "single" => single: bool,
    }
}
impl Document {
    pub fn ruler_options(&self) -> Result<RulerOptions, String> {
        self.root
            .get("rulers")
            .map_or(Ok(RulerOptions::default()), |raw| {
                serde_json::from_str(raw.get()).map_err(|e| format!("Invalid rulers: {e}"))
            })
    }
    pub fn set_ruler_options(&mut self, options: RulerOptions) -> Result<(), String> {
        otter_core::btree::raw_put(&mut self.root, "rulers", super::raw_value(&options)?);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ruler_settings_default_and_roundtrip_preserve_unrelated_fields_and_reject_invalid() {
        let mut d = Document::decode(br#"{"schemaVersion":2,"other":{"keep":7}}"#).unwrap();
        for default in [Document::decode(b"{}").unwrap(), d.clone()] {
            assert_eq!(default.ruler_options().unwrap(), RulerOptions::default());
        }
        for kind in [Kind::Line, Kind::Angle] {
            for visibility in [
                Visibility::Always,
                Visibility::Measuring,
                Visibility::Export,
            ] {
                let options = RulerOptions {
                    kind,
                    visibility,
                    single: true,
                };
                d.set_ruler_options(options).unwrap();
                let reopened = Document::decode(&d.encode().unwrap()).unwrap();
                assert_eq!(reopened.ruler_options().unwrap(), options);
                assert_eq!(reopened.root["other"].get(), r#"{"keep":7}"#);
            }
        }
        for bytes in [
            br#"{"rulers":null}"#.as_slice(),
            br#"{"rulers":{"kind":"unknown"}}"#,
            br#"{"rulers":{"single":1}}"#,
        ] {
            assert!(Document::decode(bytes).is_err());
        }
    }
}
