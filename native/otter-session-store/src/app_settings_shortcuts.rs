//! Shortcut revisions belong to this profile's settings transaction, not to the Loom connection.
use super::Document;
use crate::shortcut_policy::{Policy, MAX_REVISION};
use serde::Serialize;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutSettings {
    pub revision: u64,
    pub policy: Policy,
    pub last_request: Option<Identity>,
}
otter_core::impl_json_object! {
    for ShortcutSettings (deny_unknown) {
        req "revision" => revision: u64,
        req "policy" => policy: Policy,
        def "lastRequest" => last_request: Option<Identity>,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub source: String,
    pub id: String,
}
otter_core::impl_json_object! {
    for Identity (deny_unknown) {
        req "source" => source: String,
        req "id" => id: String,
    }
}

impl Document {
    pub fn shortcut_settings(&self) -> Result<ShortcutSettings, String> {
        let Some(raw) = self.root.get("shortcuts") else {
            return Ok(ShortcutSettings::default());
        };
        let s: ShortcutSettings = serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
        s.policy.validate()?;
        if s.revision > MAX_REVISION
            || s.last_request.as_ref().is_some_and(|identity| {
                s.revision == 0
                    || !super::valid_request_field(&identity.source, 2048)
                    || !crate::loom_locale_identifier::identifier(&identity.id)
            })
        {
            return Err("shortcut_identity_invalid".into());
        }
        Ok(s)
    }

    /// Local standalone preference edit: bump the profile revision monotonically and clear any
    /// prior remote request token so stale Loom retries receive a clean revision conflict.
    pub fn set_local_shortcuts(&mut self, policy: Policy) -> Result<u64, String> {
        policy.validate()?;
        let current = self.shortcut_settings()?;
        if current.policy == policy {
            return Ok(current.revision);
        }
        if current.revision >= MAX_REVISION {
            return Err("shortcut_revision_conflict".into());
        }
        let revision = current.revision + 1;
        let settings = ShortcutSettings {
            revision,
            policy,
            last_request: None,
        };
        otter_core::btree::raw_put(&mut self.root, "shortcuts", super::raw_value(&settings)?);
        Ok(revision)
    }

    /// An exact retry returns the original revision; no other request at that revision can mutate.
    pub fn set_shortcuts(
        &mut self,
        source: &str,
        id: &str,
        expected: u64,
        policy: Policy,
    ) -> Result<u64, String> {
        policy.validate()?;
        if !super::valid_request_field(source, 2048)
            || !crate::loom_locale_identifier::identifier(id)
        {
            return Err("shortcut_identity_invalid".into());
        }
        let current = self.shortcut_settings()?;
        let identity = Identity {
            source: source.to_owned(),
            id: id.to_owned(),
        };
        if current.last_request.as_ref() == Some(&identity) {
            return if current.policy == policy && expected.checked_add(1) == Some(current.revision)
            {
                Ok(current.revision)
            } else {
                Err("shortcut_request_id_conflict".into())
            };
        }
        if current.revision != expected || expected >= MAX_REVISION {
            return Err("shortcut_revision_conflict".into());
        }
        let revision = expected + 1;
        let settings = ShortcutSettings {
            revision,
            policy,
            last_request: Some(identity),
        };
        otter_core::btree::raw_put(&mut self.root, "shortcuts", super::raw_value(&settings)?);
        Ok(revision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_after_reopen_never_writes_over_foreign_fields_or_accepts_changed_content() {
        let mut doc = Document::decode(br#"{"schemaVersion":2,"foreign":{"keep":true}}"#).unwrap();
        assert_eq!(
            doc.set_shortcuts("loom|device|generation", "request-1", 0, Policy::default())
                .unwrap(),
            1
        );
        let bytes = doc.encode().unwrap();
        let mut copy = Document::decode(&bytes).unwrap();
        assert_eq!(
            copy.set_shortcuts("loom|device|generation", "request-1", 0, Policy::default())
                .unwrap(),
            1
        );
        let mut p = Policy::default();
        p.fullscreen.enabled = true;
        assert!(copy
            .set_shortcuts("loom|device|generation", "request-1", 0, p.clone())
            .is_err());
        assert!(copy.set_shortcuts("other", "request-1", 0, p).is_err());
        assert_eq!(bytes, copy.encode().unwrap());
        assert!(String::from_utf8(bytes)
            .unwrap()
            .contains(r#""foreign":{"keep":true}"#));
        assert!(Document::decode(br#"{"shortcuts":null}"#).is_err());
    }

    #[test]
    fn local_shortcut_edit_bumps_revision_and_invalidates_stale_remote_retry() {
        let mut doc = Document::decode(br#"{"schemaVersion":2,"foreign":{"keep":1}}"#).unwrap();
        assert_eq!(
            doc.set_shortcuts("loom|dev|gen", "req-1", 0, Policy::default())
                .unwrap(),
            1
        );
        let snipaste = crate::shortcut_presets::Preset::Snipaste.policy(Default::default());
        assert_eq!(doc.set_local_shortcuts(snipaste.clone()).unwrap(), 2);
        // Repeating the identical policy is a no-op and preserves revision.
        assert_eq!(doc.set_local_shortcuts(snipaste.clone()).unwrap(), 2);
        // A stale Loom request at expected revision 1 now gets a clean revision conflict.
        assert_eq!(
            doc.set_shortcuts("loom|dev|gen", "req-2", 1, Policy::default()),
            Err("shortcut_revision_conflict".into())
        );
        let reopened = Document::decode(&doc.encode().unwrap()).unwrap();
        assert_eq!(reopened.shortcut_settings().unwrap().policy, snipaste);
        assert_eq!(reopened.shortcut_settings().unwrap().revision, 2);
    }
}
