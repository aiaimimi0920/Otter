//! Persist the last accepted request with the policy so an exact network retry has no side effect.
use super::{valid_request_field, Document};
use crate::loom_locale_protocol::identifier;
use otter_core::pin_interaction_policy::{PinInteractionPolicy, MAX_REVISION};
use serde::{Deserialize, Serialize};

const KEY: &str = "pinInteraction";

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PinInteractionSettings {
    pub revision: u64,
    pub policy: PinInteractionPolicy,
    last_request: Option<Identity>,
}
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    source: String,
    id: String,
}
impl Identity {
    fn valid(&self) -> bool {
        valid_request_field(&self.source, 2048) && identifier(&self.id)
    }
}
impl Document {
    pub fn pin_interaction(&self) -> Result<PinInteractionSettings, String> {
        let Some(value) = self.root.get(KEY) else {
            return Ok(PinInteractionSettings::default());
        };
        // Migrate only the pre-privacy local profile. A missing or malformed
        // wire field must never turn off protection by deserialization default.
        let mut stored = value.clone();
        if let Some(policy) = stored
            .get_mut("policy")
            .and_then(serde_json::Value::as_object_mut)
        {
            policy.entry("forceRedaction").or_insert(false.into());
        }
        let settings: PinInteractionSettings =
            serde_json::from_value(stored).map_err(|e| e.to_string())?;
        if settings.revision > MAX_REVISION
            || settings.last_request.as_ref().is_some_and(|id| !id.valid())
            || (settings.revision == 0) != settings.last_request.is_none()
        {
            return Err("pin_interaction_identity_invalid".into());
        }
        Ok(settings)
    }
    pub fn set_pin_interaction(
        &mut self,
        source: &str,
        id: &str,
        expected: u64,
        policy: PinInteractionPolicy,
    ) -> Result<u64, &'static str> {
        let identity = Identity {
            source: source.into(),
            id: id.into(),
        };
        if !identity.valid() {
            return Err("pin_interaction_identity_invalid");
        }
        let current = self.pin_interaction().map_err(|_| "settings_invalid")?;
        if current.last_request.as_ref() == Some(&identity) {
            return if current.policy == policy && expected.checked_add(1) == Some(current.revision)
            {
                Ok(current.revision)
            } else {
                Err("pin_interaction_request_id_conflict")
            };
        }
        if current.revision != expected || expected >= MAX_REVISION {
            return Err("pin_interaction_revision_conflict");
        }
        let revision = expected + 1;
        let next = PinInteractionSettings {
            revision,
            policy,
            last_request: Some(identity),
        };
        self.root.insert(
            KEY.into(),
            serde_json::to_value(next).map_err(|_| "settings_invalid")?,
        );
        Ok(revision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use otter_core::pin_interaction_policy::PinDoubleClickAction as Action;

    #[test]
    fn pin_interaction_exact_retry_survives_reopen_without_losing_other_settings() {
        let source = "loom|device|generation";
        let mut document =
            Document::decode(br#"{"schemaVersion":2,"foreign":{"keep":true}}"#).unwrap();
        let policy = PinInteractionPolicy {
            double_click_action: Action::CopyAndClose,
            force_redaction: true,
        };
        assert_eq!(
            document.set_pin_interaction(source, "first", 0, policy),
            Ok(1)
        );
        let bytes = document.encode().unwrap();
        let mut copy = Document::decode(&bytes).unwrap();
        assert_eq!(copy.set_pin_interaction(source, "first", 0, policy), Ok(1));
        assert_eq!(
            copy.set_pin_interaction(
                source,
                "first",
                0,
                PinInteractionPolicy {
                    force_redaction: false,
                    ..policy
                }
            ),
            Err("pin_interaction_request_id_conflict"),
        );
        assert_eq!(
            copy.set_pin_interaction(source, "first", 0, PinInteractionPolicy::default()),
            Err("pin_interaction_request_id_conflict"),
        );
        assert_eq!(
            copy.set_pin_interaction("other", "first", 0, policy),
            Err("pin_interaction_revision_conflict"),
        );
        assert_eq!(copy.pin_interaction().unwrap().policy, policy);
        assert_eq!(copy.encode().unwrap(), bytes);
        assert!(String::from_utf8(bytes)
            .unwrap()
            .contains(r#""foreign":{"keep":true}"#));
    }

    #[test]
    fn pin_interaction_legacy_profile_preserves_action_and_upgrades_on_explicit_save() {
        let mut old = Document::decode(
            br#"{"pinInteraction":{"revision":4,
            "lastRequest":{"source":"loom|device|generation","id":"previous"},
            "policy":{"doubleClickAction":"close"}}}"#,
        )
        .unwrap();
        let applied = old.pin_interaction().unwrap();
        assert_eq!(applied.revision, 4);
        assert_eq!(applied.policy.double_click_action, Action::Close);
        assert!(!applied.policy.force_redaction);
        let next = PinInteractionPolicy {
            force_redaction: true,
            ..applied.policy
        };
        assert_eq!(
            old.set_pin_interaction("loom|device|generation", "new", 4, next),
            Ok(5)
        );
        let saved = Document::decode(&old.encode().unwrap())
            .unwrap()
            .pin_interaction()
            .unwrap();
        assert_eq!(saved.policy, next);
        assert_eq!(saved.revision, 5);
    }

    #[test]
    fn pin_interaction_store_rejects_unbound_revision_and_unknown_policy() {
        for input in [
            br#"{"pinInteraction":null}"#.as_slice(),
            br#"{"pinInteraction":{"revision":1,"lastRequest":null,"policy":{"doubleClickAction":"none"}}}"#,
            br#"{"pinInteraction":{"revision":0,"lastRequest":null,"policy":{"doubleClickAction":"new-action"}}}"#,
            br#"{"pinInteraction":{"revision":0,"policy":{"doubleClickAction":"none","forceRedaction":null}}}"#,
            br#"{"pinInteraction":{"revision":0,"policy":{"doubleClickAction":"none","forceRedaction":0}}}"#,
        ] {
            assert!(Document::decode(input).is_err());
        }
        assert_eq!(
            Document::default().pin_interaction().unwrap(),
            PinInteractionSettings::default()
        );
    }
}
