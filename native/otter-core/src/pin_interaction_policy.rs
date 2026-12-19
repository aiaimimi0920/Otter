//! Per-device pin interactions. The privacy choice is explicit on the wire.
use serde::Serialize;

pub const MAX_REVISION: u64 = (1 << 53) - 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PinDoubleClickAction {
    #[default]
    Minify,
    CopyAndClose,
    Close,
    ToggleActualSize,
    None,
}
crate::impl_json_enum! {
    for PinDoubleClickAction {
        "minify" => Minify,
        "copy-and-close" => CopyAndClose,
        "close" => Close,
        "toggle-actual-size" => ToggleActualSize,
        "none" => None,
    }
}
impl PinDoubleClickAction {
    pub const ALL: [Self; 5] = [
        Self::Minify,
        Self::CopyAndClose,
        Self::Close,
        Self::ToggleActualSize,
        Self::None,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PinInteractionPolicy {
    pub double_click_action: PinDoubleClickAction,
    pub force_redaction: bool,
}
crate::impl_json_object! {
    for PinInteractionPolicy (deny_unknown) {
        req "doubleClickAction" => double_click_action: PinDoubleClickAction,
        req "forceRedaction" => force_redaction: bool,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn pin_interaction_policy_has_five_exact_wire_values() {
        let values = [
            "minify",
            "copy-and-close",
            "close",
            "toggle-actual-size",
            "none",
        ];
        assert_eq!(PinDoubleClickAction::ALL.len(), values.len());
        for (action, wire) in PinDoubleClickAction::ALL.into_iter().zip(values) {
            assert_eq!(
                serde_json::to_value(action).unwrap(),
                Value::String(wire.into()),
                "{action:?}"
            );
            let expected = PinInteractionPolicy {
                double_click_action: action,
                force_redaction: true,
            };
            let input = json!({"doubleClickAction": wire, "forceRedaction": true});
            assert_eq!(
                serde_json::from_value::<PinInteractionPolicy>(input.clone()).unwrap(),
                expected,
                "{wire}"
            );
            assert_eq!(serde_json::to_value(expected).unwrap(), input, "{wire}");
        }
    }

    #[test]
    fn pin_interaction_policy_does_not_deserialize_implicit_or_extra_authority() {
        let inputs = [
            ("empty", json!({})),
            ("null", Value::Null),
            (
                "wrong spelling",
                json!({"doubleClickAction": "CopyAndClose", "forceRedaction": false}),
            ),
            (
                "new action",
                json!({"doubleClickAction": "run-command", "forceRedaction": false}),
            ),
            (
                "integer",
                json!({"doubleClickAction": 0, "forceRedaction": false}),
            ),
            ("missing redaction", json!({"doubleClickAction": "none"})),
            (
                "non-boolean",
                json!({"doubleClickAction": "none", "forceRedaction": "false"}),
            ),
            (
                "unknown data",
                json!({"doubleClickAction": "none", "argument": "", "forceRedaction": false}),
            ),
            (
                "wrong key",
                json!({"double_click_action": "none", "forceRedaction": false}),
            ),
        ];
        for (name, input) in inputs {
            assert!(
                serde_json::from_value::<PinInteractionPolicy>(input).is_err(),
                "{name}"
            );
        }
        assert!(serde_json::from_str::<PinInteractionPolicy>(
            r#"{"doubleClickAction":"none","doubleClickAction":"close","forceRedaction":false}"#
        )
        .is_err());
    }

    #[test]
    fn old_profile_default_is_the_existing_minify_gesture() {
        assert_eq!(
            PinInteractionPolicy::default(),
            PinInteractionPolicy {
                double_click_action: PinDoubleClickAction::Minify,
                force_redaction: false,
            }
        );
    }

    #[test]
    fn pin_interaction_revision_stops_at_exact_javascript_boundary() {
        let max: serde_json::Value = serde_json::from_str("9007199254740991").unwrap();
        let first_invalid: serde_json::Value = serde_json::from_str("9007199254740992").unwrap();
        assert_eq!(max.as_u64(), Some(MAX_REVISION));
        assert_eq!(first_invalid.as_u64(), Some(MAX_REVISION + 1));
        assert_eq!((MAX_REVISION as f64) as u64, MAX_REVISION);
        assert_eq!(MAX_REVISION as f64 + 1.0, (MAX_REVISION + 2) as f64);
        let (stored, reopened): (String, u64) = (
            serde_json::to_string(&MAX_REVISION).unwrap(),
            serde_json::from_value(max).unwrap(),
        );
        assert_eq!(stored, "9007199254740991");
        assert_eq!(reopened, MAX_REVISION);
    }
}
