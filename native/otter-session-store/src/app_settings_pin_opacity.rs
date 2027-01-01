//! Persist the global pin-opacity 5% wheel-floor lock; defaults to enabled (`true`) on existing and fresh profiles.
use super::Document;
use serde_json::value::RawValue;

const KEY: &str = "pinOpacityFloorLocked";

impl Document {
    pub fn pin_opacity_floor_locked(&self) -> Result<bool, String> {
        match self.root.get(KEY) {
            None => Ok(true),
            Some(raw) => serde_json::from_str::<bool>(raw.get())
                .map_err(|_| "Invalid pinOpacityFloorLocked: expected boolean".into()),
        }
    }

    pub fn set_pin_opacity_floor_locked(&mut self, locked: bool) {
        let literal = if locked { "true" } else { "false" };
        otter_core::btree::raw_put(
            &mut self.root,
            KEY,
            RawValue::from_string(literal.into()).unwrap(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_opacity_floor_lock_defaults_true_roundtrips_and_rejects_non_bool() {
        let mut doc = Document::decode(br#"{"schemaVersion":2,"other":{"keep":9}}"#).unwrap();
        assert!(Document::decode(b"{}")
            .unwrap()
            .pin_opacity_floor_locked()
            .unwrap());
        assert!(doc.pin_opacity_floor_locked().unwrap());
        for locked in [false, true] {
            doc.set_pin_opacity_floor_locked(locked);
            let reopened = Document::decode(&doc.encode().unwrap()).unwrap();
            assert_eq!(reopened.pin_opacity_floor_locked().unwrap(), locked);
            assert_eq!(reopened.root["other"].get(), r#"{"keep":9}"#);
        }
        for bad in [
            br#"{"pinOpacityFloorLocked":null}"#.as_slice(),
            br#"{"pinOpacityFloorLocked":1}"#,
            br#"{"pinOpacityFloorLocked":"true"}"#,
        ] {
            assert!(Document::decode(bad).is_err());
        }
    }
}
