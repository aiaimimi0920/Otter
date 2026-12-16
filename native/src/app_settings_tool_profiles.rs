//! Optional persisted memory for every Pin sub-control's last-selected creation style.
//! Untouched legacy documents gain no extra JSON field on read or plain encode.
use super::Document;
use otter_runtime::tool_profiles::SavedToolProfiles;

const KEY: &str = "lastToolProfiles";

impl Document {
    pub fn last_tool_profiles(&self) -> Result<Option<SavedToolProfiles>, String> {
        let Some(raw) = self.root.get(KEY) else {
            return Ok(None);
        };
        let parsed: SavedToolProfiles =
            serde_json::from_value(raw.clone()).map_err(|e| format!("{KEY}: {e}"))?;
        parsed.validate().map_err(|e| format!("{KEY}: {e}"))?;
        Ok(Some(parsed))
    }

    pub fn set_last_tool_profiles(&mut self, value: &SavedToolProfiles) -> Result<(), String> {
        value.validate().map_err(|e| format!("{KEY}: {e}"))?;
        let json = serde_json::to_value(value).map_err(|e| e.to_string())?;
        self.root.insert(KEY.into(), json);
        Ok(())
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
mod tests {
    use super::*;
    use otter_core::stroke_style::{Color, StrokeStyle};
    use otter_runtime::{editor::Tool, tool_profiles::ToolProfiles};
    use serde_json::{json, Value};

    fn stored(doc: &Document) -> Value {
        serde_json::from_slice(&doc.encode().unwrap()).unwrap()
    }

    #[test]
    fn untouched_profile_keeps_wire_clean_and_roundtrips_blue_purple_rectangle_style() {
        let mut doc = Document::decode(br#"{"schemaVersion":2,"keep":{"a":1}}"#).unwrap();
        assert!(doc.last_tool_profiles().unwrap().is_none());
        assert!(stored(&doc).get(KEY).is_none());

        let mut profiles = ToolProfiles::default();
        let rect_style = StrokeStyle::default()
            .with_color(Color(37, 99, 235))
            .with_fill(Some(Color(147, 51, 234)))
            .with_width(6.0)
            .unwrap()
            .with_corner_radius(14.0)
            .unwrap();
        profiles.record_active(Tool::Rectangle, rect_style);
        let saved = SavedToolProfiles::capture(&profiles, true, 72);
        doc.set_last_tool_profiles(&saved).unwrap();

        let reopened = Document::decode(&doc.encode().unwrap()).unwrap();
        let restored_wire = reopened.last_tool_profiles().unwrap().unwrap();
        assert_eq!(restored_wire, saved);
        assert_eq!(stored(&reopened)["keep"], json!({"a":1}));

        let mut fresh = ToolProfiles::default();
        restored_wire.apply_to(&mut fresh).unwrap();
        let switched = fresh.switch(Tool::Pan, Tool::Rectangle, StrokeStyle::default());
        assert_eq!(switched.color(), Color(37, 99, 235));
        assert_eq!(switched.fill(), Some(Color(147, 51, 234)));
        assert_eq!(switched.width(), 6.0);
        assert_eq!(switched.corner_radius(), 14.0);
        assert!(restored_wire.erase_annotations_only);
        assert_eq!(restored_wire.spotlight_percent, 72);

        let mut bad = stored(&reopened);
        bad[KEY]["spotlightPercent"] = json!(150);
        assert!(Document::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
    }
}
