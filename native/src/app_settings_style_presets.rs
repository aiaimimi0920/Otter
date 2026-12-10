//! Profile ownership for the complete, validated style banks. Missing data has no disk side effect.
use super::Document;
use otter_core::tool_style_presets::{PresetFamily, StylePresetSlot, ToolStylePresets, SLOT_COUNT};

const KEY: &str = "toolStylePresets";

impl Document {
    pub(crate) fn tool_style_presets(&self) -> Result<ToolStylePresets, String> {
        self.root.get(KEY).map_or_else(
            || Ok(ToolStylePresets::default()),
            |value| serde_json::from_value(value.clone()).map_err(|e| format!("{KEY}: {e}")),
        )
    }

    /// Write only this field, through the existing settings publisher. Unchanged stock
    /// slots need not appear in a profile when the user has not requested a write.
    pub(crate) fn write_style_preset(
        &mut self,
        index: usize,
        slot: StylePresetSlot,
    ) -> Result<(), String> {
        let mut data = self.tool_style_presets()?;
        if !data.overwrite(index, slot) {
            return Err("Invalid personal style preset".into());
        }
        let value = serde_json::to_value(data).map_err(|e| e.to_string())?;
        self.root.insert(KEY.into(), value);
        Ok(())
    }

    pub(crate) fn reset_style_preset(
        &mut self,
        family: PresetFamily,
        index: usize,
    ) -> Result<(), String> {
        if index >= SLOT_COUNT {
            return Err("Invalid personal style preset index".into());
        }
        self.write_style_preset(index, ToolStylePresets::default().slot(family, index))
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
mod tests {
    use super::*;
    use otter_core::stroke_style::Color;
    use serde_json::{json, Value};

    fn stored(doc: &Document) -> Value {
        serde_json::from_slice(&doc.encode().unwrap()).unwrap()
    }

    #[test]
    fn legacy_profile_does_not_gain_a_field_on_read_or_plain_encode() {
        let doc = Document::decode(br#"{"schemaVersion":1,"unowned":{"number":42}}"#).unwrap();
        assert_eq!(
            doc.tool_style_presets().unwrap(),
            ToolStylePresets::default()
        );
        assert!(stored(&doc).get(KEY).is_none());
        assert_eq!(stored(&doc)["unowned"], json!({"number":42}));
    }

    #[test]
    fn preset_edit_and_reset_keep_other_fields_and_other_slots() {
        let mut doc = Document::decode(br#"{"schemaVersion":1,"unowned":{"number":42}}"#).unwrap();
        let seeds = doc.tool_style_presets().unwrap();
        let family = PresetFamily::StrokeAndShape;
        let StylePresetSlot::Geometry(mut s) = seeds.slot(family, 0) else {
            unreachable!()
        };
        s.paint.color = Color(6, 9, 11);
        s.width = 23.;
        doc.write_style_preset(2, StylePresetSlot::Geometry(s))
            .unwrap();
        s.width = 27.;
        doc.write_style_preset(1, StylePresetSlot::Geometry(s))
            .unwrap();
        let mut reopened = Document::decode(&doc.encode().unwrap()).unwrap();
        assert_eq!(
            reopened.tool_style_presets().unwrap().slot(family, 1),
            StylePresetSlot::Geometry(s)
        );
        reopened.reset_style_preset(family, 1).unwrap();
        let saved = reopened.tool_style_presets().unwrap();
        assert_eq!(saved.slot(family, 1), seeds.slot(family, 1));
        assert_ne!(saved.slot(family, 2), seeds.slot(family, 2));
        assert_eq!(stored(&reopened)["unowned"], json!({"number":42}));
        assert_eq!(stored(&reopened)["schemaVersion"], 1);
    }

    #[test]
    fn invalid_edits_leave_document_unchanged_and_corrupt_wire_is_rejected() {
        let mut doc = Document::default();
        let family = PresetFamily::Redact;
        let original = doc.encode().unwrap();
        let StylePresetSlot::Redact(mut s) = doc.tool_style_presets().unwrap().slot(family, 0)
        else {
            unreachable!()
        };
        assert!(doc.reset_style_preset(family, SLOT_COUNT).is_err());
        s.width = 1000.;
        assert!(doc
            .write_style_preset(0, StylePresetSlot::Redact(s))
            .is_err());
        assert_eq!(doc.encode().unwrap(), original);
        let mut wire = stored(&doc);
        wire[KEY] = json!(null);
        assert!(Document::decode(&serde_json::to_vec(&wire).unwrap()).is_err());
    }

    #[test]
    fn style_preset_save_does_not_replace_pin_policy_or_beautify_memory() {
        let mut doc = Document::default();
        doc.set_pin_interaction("loom|device|generation", "pin_test", 0, Default::default())
            .unwrap();
        doc.set_export_beautify_default(None).unwrap();
        let before = stored(&doc);
        doc.reset_style_preset(PresetFamily::Text, 2).unwrap();
        let mut reopened = stored(&Document::decode(&doc.encode().unwrap()).unwrap());
        assert!(reopened.as_object_mut().unwrap().remove(KEY).is_some());
        assert_eq!(reopened, before);
    }
}
