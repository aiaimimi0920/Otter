//! Device-level consent for new deliveries, independent of server InboxPolicy, without changing accepted-association lifecycles.
use serde::Serialize;
use serde_json::{Map, Value};

pub const MAX_BYTES: usize = 1024;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Auto,
    #[default]
    Confirm,
    Reject,
}
crate::impl_json_enum! {
    for Policy { "auto" => Auto, "confirm" => Confirm, "reject" => Reject }
}
#[derive(Clone, Copy)]
pub enum Change {
    Policy(Policy),
    Selection(Policy),
    Paused(bool),
}
impl From<Policy> for Change {
    fn from(policy: Policy) -> Self {
        Self::Policy(policy)
    }
}

#[derive(Clone, Debug)]
pub struct Document(Map<String, Value>);
impl Default for Document {
    fn default() -> Self {
        Self(crate::json_map_lit! {
            "version" => 1,
            "policy" => "confirm",
        })
    }
}
impl Document {
    pub fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() > MAX_BYTES {
            return Err("Receive policy exceeds 1 KiB");
        }
        let Value::Object(root) =
            crate::json_utf8::from_slice(bytes).map_err(|_| "Invalid receive policy JSON")?
        else {
            return Err("Receive policy must be an object");
        };
        if root.get("version").and_then(Value::as_u64) != Some(1) {
            return Err("Unsupported receive policy version");
        }
        Ok(Self(root))
    }
    /// Reject unreadable fields in existing files; only whole-file absence lets profile owners choose manual defaults.
    pub fn policy(&self) -> Policy {
        match self.0.get("policy").and_then(Value::as_str) {
            Some("auto") => Policy::Auto,
            Some("confirm") => Policy::Confirm,
            Some("reject") => Policy::Reject,
            _ => Policy::Reject,
        }
    }
    pub fn with_policy(&self, policy: Policy) -> Result<Vec<u8>, &'static str> {
        self.with_change(Change::Policy(policy))
    }
    /// Missing fields preserve existing native v1 compatibility; present-invalid fields must pause, never silently participate in receiving.
    pub fn paused(&self) -> bool {
        self.0
            .get("paused")
            .is_some_and(|value| value.as_bool() != Some(false))
    }
    pub fn with_change(&self, change: Change) -> Result<Vec<u8>, &'static str> {
        let mut root = self.0.clone();
        match change {
            Change::Policy(policy) | Change::Selection(policy) => {
                let code = match policy {
                    Policy::Auto => "auto",
                    Policy::Confirm => "confirm",
                    Policy::Reject => "reject",
                };
                crate::btree::put_json(&mut root, "policy", Value::from(code));
                if matches!(change, Change::Selection(_)) {
                    crate::btree::put_json(&mut root, "paused", Value::Bool(false));
                }
            }
            Change::Paused(paused) => {
                crate::btree::put_json(&mut root, "paused", Value::Bool(paused));
            }
        }
        let bytes = crate::json_utf8::to_vec(&root).map_err(|_| "Invalid receive policy JSON")?;
        if bytes.len() > MAX_BYTES {
            return Err("Receive policy exceeds 1 KiB");
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selecting_receive_mode_resumes_paused_receiver_after_roundtrip() {
        let paused = Document::decode(br#"{"version":1,"policy":"auto","paused":true}"#).unwrap();
        for policy in [Policy::Auto, Policy::Confirm, Policy::Reject] {
            let next =
                Document::decode(&paused.with_change(Change::Selection(policy)).unwrap()).unwrap();
            assert_eq!(next.policy(), policy);
            assert!(!next.paused());
        }
    }
    #[test]
    fn receive_policy_missing_default_and_invalid_fields_fail_closed() {
        assert_eq!(Document::default().policy(), Policy::Confirm);
        for bytes in [
            br#"{"version":1}"#.as_slice(),
            br#"{"version":1,"policy":null}"#,
            br#"{"version":1,"policy":"AUTO"}"#,
            br#"{"version":1,"policy":true}"#,
        ] {
            assert_eq!(Document::decode(bytes).unwrap().policy(), Policy::Reject);
        }
        for bytes in [b"[]".as_slice(), b"{", br#"{"version":2,"policy":"auto"}"#] {
            assert!(Document::decode(bytes).is_err());
        }
        let (prefix, suffix) = (r#"{"version":1,"policy":"auto","future":""#, r#""}"#);
        let padding = "x".repeat(MAX_BYTES - prefix.len() - suffix.len());
        let at_limit = format!("{prefix}{padding}{suffix}");
        assert_eq!(
            Document::decode(at_limit.as_bytes()).unwrap().policy(),
            Policy::Auto
        );
        let oversized = format!("{prefix}{padding}x{suffix}");
        assert_eq!(
            Document::decode(oversized.as_bytes()).unwrap_err(),
            "Receive policy exceeds 1 KiB"
        );
    }
    #[test]
    fn receive_policy_roundtrip_preserves_extensions_and_all_three_values() {
        let original =
            Document::decode(br#"{"version":1,"policy":"reject","future":{"x":[1,2]}}"#).unwrap();
        for policy in [Policy::Auto, Policy::Confirm, Policy::Reject] {
            let bytes = original.with_policy(policy).unwrap();
            let next = Document::decode(&bytes).unwrap();
            assert_eq!(next.policy(), policy);
            assert_eq!(next.0["future"], original.0["future"]);
        }
        assert_eq!(original.policy(), Policy::Reject);
    }
    #[test]
    fn receive_policy_pause_is_independent_compatible_and_fail_closed() {
        let legacy = Document::decode(br#"{"version":1,"policy":"auto","future":[1]}"#).unwrap();
        assert!(!legacy.paused());
        let paused = Document::decode(&legacy.with_change(Change::Paused(true)).unwrap()).unwrap();
        assert!(paused.paused());
        assert_eq!(paused.policy(), Policy::Auto);
        let manual = Document::decode(&paused.with_policy(Policy::Confirm).unwrap()).unwrap();
        assert!(manual.paused());
        assert_eq!(manual.0["future"], legacy.0["future"]);
        assert!(
            !Document::decode(&manual.with_change(Change::Paused(false)).unwrap())
                .unwrap()
                .paused()
        );
        for value in [Value::Null, Value::String("false".into()), Value::from(0)] {
            let bytes = serde_json::to_vec(
                &serde_json::json!({"version":1,"policy":"auto","paused":value}),
            )
            .unwrap();
            assert!(Document::decode(&bytes).unwrap().paused());
        }
    }
}
