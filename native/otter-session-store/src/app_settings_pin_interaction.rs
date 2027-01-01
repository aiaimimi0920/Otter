//! Persist the last accepted request with the policy so an exact network retry has no side effect.
use super::{valid_request_field, Document};
use crate::loom_locale_identifier::identifier;
use otter_core::pin_interaction_policy::{PinInteractionPolicy, MAX_REVISION};
use serde::{Deserialize, Serialize};

const KEY: &str = "pinInteraction";

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PinInteractionSettings {
    pub revision: u64,
    pub policy: PinInteractionPolicy,
    last_request: Option<Identity>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
struct Identity {
    source: String,
    id: String,
}
otter_core::impl_json_object! {
    for Identity (deny_unknown) {
        req "source" => source: String,
        req "id" => id: String,
    }
}
impl Identity {
    fn valid(&self) -> bool {
        valid_request_field(&self.source, 2048) && identifier(&self.id)
    }
}
struct WireSettings {
    revision: u64,
    policy: WirePolicy,
    last_request: Option<Identity>,
}
otter_core::impl_json_object! {
    for WireSettings (deny_unknown) {
        req "revision" => revision: u64,
        req "policy" => policy: WirePolicy,
        def "lastRequest" => last_request: Option<Identity>,
    }
}
struct WirePolicy {
    double_click_action: otter_core::pin_interaction_policy::PinDoubleClickAction,
    force_redaction: bool,
}
otter_core::impl_json_object! {
    for WirePolicy (deny_unknown) {
        req "doubleClickAction" => double_click_action: otter_core::pin_interaction_policy::PinDoubleClickAction,
        def "forceRedaction" => force_redaction: bool [with present_bool],
    }
}
fn present_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    bool::deserialize(d)
}
impl Document {
    pub fn pin_interaction(&self) -> Result<PinInteractionSettings, String> {
        let Some(raw) = self.root.get(KEY) else {
            return Ok(PinInteractionSettings::default());
        };
        // Migrate only the pre-privacy local profile. A present null or malformed
        // wire field fails closed through `present_bool` rather than defaulting off.
        let wire: WireSettings = serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
        let settings = PinInteractionSettings {
            revision: wire.revision,
            policy: PinInteractionPolicy {
                double_click_action: wire.policy.double_click_action,
                force_redaction: wire.policy.force_redaction,
            },
            last_request: wire.last_request,
        };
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
        otter_core::btree::raw_put(
            &mut self.root,
            KEY,
            super::raw_value(&next).map_err(|_| "settings_invalid")?,
        );
        Ok(revision)
    }
    /// Local standalone preference edit: bumps revision with a valid local request identity
    /// so stale remote Loom retries still receive a clean revision conflict.
    pub fn set_local_pin_interaction(
        &mut self,
        policy: PinInteractionPolicy,
    ) -> Result<u64, String> {
        let current = self.pin_interaction()?;
        if current.policy == policy {
            return Ok(current.revision);
        }
        let next_id = format!("local-{}", current.revision.saturating_add(1));
        self.set_pin_interaction("otter-local", &next_id, current.revision, policy)
            .map_err(str::to_owned)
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

    #[test]
    fn local_pin_interaction_edit_bumps_revision_and_persists_cleanly() {
        let mut doc = Document::decode(br#"{"schemaVersion":2,"foreign":{"keep":1}}"#).unwrap();
        let next = PinInteractionPolicy {
            double_click_action: Action::ToggleActualSize,
            force_redaction: true,
        };
        assert_eq!(doc.set_local_pin_interaction(next).unwrap(), 1);
        assert_eq!(doc.set_local_pin_interaction(next).unwrap(), 1);
        let mut reopened = Document::decode(&doc.encode().unwrap()).unwrap();
        assert_eq!(reopened.pin_interaction().unwrap().policy, next);
        assert_eq!(reopened.pin_interaction().unwrap().revision, 1);
        assert_eq!(
            reopened.set_pin_interaction(
                "loom|dev|gen",
                "r1",
                0,
                PinInteractionPolicy {
                    double_click_action: Action::Close,
                    force_redaction: false,
                }
            ),
            Err("pin_interaction_revision_conflict")
        );
    }
}
