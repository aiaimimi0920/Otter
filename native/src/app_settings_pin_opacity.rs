//! Persist the global pin-opacity 5% wheel-floor lock; defaults to enabled (`true`) on existing and fresh profiles.
use super::Document;
use serde_json::Value;

const KEY: &str = "pinOpacityFloorLocked";

impl Document {
    pub fn pin_opacity_floor_locked(&self) -> Result<bool, String> {
        match self.root.get(KEY) {
            None => Ok(true),
            Some(Value::Bool(locked)) => Ok(*locked),
            Some(_) => Err("Invalid pinOpacityFloorLocked: expected boolean".into()),
        }
    }

    pub fn set_pin_opacity_floor_locked(&mut self, locked: bool) {
        self.root.insert(KEY.into(), Value::Bool(locked));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_opacity_floor_lock_defaults_true_roundtrips_and_rejects_non_bool() {
        for bytes in [
            b"{}".as_slice(),
            br#"{"schemaVersion":2,"other":{"keep":9}}"#,
        ] {
            let mut doc = Document::decode(bytes).unwrap();
            assert!(doc.pin_opacity_floor_locked().unwrap());
            for locked in [false, true] {
                doc.set_pin_opacity_floor_locked(locked);
                let reopened = Document::decode(&doc.encode().unwrap()).unwrap();
                assert_eq!(reopened.pin_opacity_floor_locked().unwrap(), locked);
                assert_eq!(doc.root.get("other"), reopened.root.get("other"));
            }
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
