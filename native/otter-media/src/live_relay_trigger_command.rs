//! Explicit trigger-configuration intent; evaluates no conditions, contains no credentials, and fixes Surface identity to this actual viewing host.
use crate::live_relay_trigger_registration::{Binding, Condition, Error, Registration, Target};
use serde::Serialize;
pub const MAX_TEXT: usize = 16 * 1024;
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    pub binding_id: String,
    pub enabled: bool,
    pub condition: Condition,
    pub target: Target,
}
otter_core::impl_json_object! {
    for Command (deny_unknown) {
        req "bindingId" => binding_id: String,
        req "enabled" => enabled: bool,
        req "condition" => condition: Condition,
        req "target" => target: Target,
    }
}
#[cfg(test)]
#[path = "live_relay_trigger_command_tests.rs"]
mod tests;
impl Command {
    pub fn parse(text: &str) -> Result<Self, Error> {
        if text.len() > MAX_TEXT {
            return Err(Error::Limit);
        }
        let command: Self = serde_json::from_str(text).map_err(|_| Error::Json)?;
        command.validate()?;
        Ok(command)
    }
    pub fn validate(&self) -> Result<(), Error> {
        self.registration("viewer:validation").validate()
    }
    fn registration(&self, device: &str) -> Registration {
        Registration {
            binding: Binding {
                binding_id: self.binding_id.clone(),
                observation_id: self.condition.observation_id.clone(),
                condition_revision: self.condition.revision,
                authorized_by: device.into(),
                enabled: self.enabled,
            },
            condition: self.condition.clone(),
            target: self.target.clone(),
            armed: true,
            last_match: false,
            pending_offline_match: false,
        }
    }
    pub fn matches(&self, actual: &Registration, device: &str) -> bool {
        let expected = self.registration(device);
        actual.binding == expected.binding
            && actual.condition == expected.condition
            && actual.target == expected.target
    }
    /// Updates and disabling both create a new revision; disabling cannot promise cancellation of already reserved Surface actions.
    pub fn update(registration: &Registration, disable: bool) -> Option<Self> {
        let mut condition = registration.condition.clone();
        condition.revision = condition.revision.checked_add(1)?;
        Some(Self {
            binding_id: registration.binding.binding_id.clone(),
            enabled: !disable && registration.binding.enabled,
            condition,
            target: registration.target.clone(),
        })
    }
}
