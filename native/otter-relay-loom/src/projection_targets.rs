//! Atomic send-target catalog validation; advertisements are not offline-send capability and create no requests.
use super::{envelope, Error, MAX_JSON};
use serde::Deserialize;
use std::collections::HashSet;
#[path = "projection_target_routes.rs"]
mod routes;
pub use routes::Route;
pub const MAX_TARGETS: usize = 64;
pub const MAX_GROUPS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Confirm,
    Auto,
}
otter_core::impl_json_enum! {
    for Policy { "confirm" => Confirm, "auto" => Auto }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Complete,
    Partial,
    Busy,
    Unavailable,
}
otter_core::impl_json_enum! {
    for Status {
        "complete" => Complete,
        "partial" => Partial,
        "busy" => Busy,
        "unavailable" => Unavailable,
    }
}
#[derive(Debug)]
pub struct Target {
    id: String,
    name: String,
    policy: Policy,
    route: Route,
}
impl Target {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn policy(&self) -> Policy {
        self.policy
    }
    pub fn route(&self) -> &Route {
        &self.route
    }
}
#[derive(Debug)]
pub struct Group {
    group_id: String,
    name: String,
    target_ids: Vec<String>,
    unavailable_count: usize,
}
otter_core::impl_json_object! {
    for Group (allow_unknown) {
        req "groupId" => group_id: String,
        req "name" => name: String,
        req "targetIds" => target_ids: Vec<String>,
        req "unavailableCount" => unavailable_count: usize,
    }
}
impl Group {
    pub fn id(&self) -> &str {
        &self.group_id
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn target_ids(&self) -> &[String] {
        &self.target_ids
    }
    pub fn unavailable_count(&self) -> usize {
        self.unavailable_count
    }
}
#[derive(Debug)]
pub struct Directory {
    origin: String,
    targets: Vec<Target>,
    status: Status,
    groups: Option<Vec<Group>>,
    users: Vec<User>,
}
#[derive(Debug)]
pub struct User {
    user_id: String,
    issuer: String,
    account_id: String,
    name: String,
    target_ids: Vec<String>,
}
otter_core::impl_json_object! {
    for User (allow_unknown) {
        req "userId" => user_id: String,
        req "issuer" => issuer: String,
        req "accountId" => account_id: String,
        req "name" => name: String,
        req "targetIds" => target_ids: Vec<String>,
    }
}
impl User {
    pub fn id(&self) -> &str {
        &self.user_id
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn target_ids(&self) -> &[String] {
        &self.target_ids
    }
}
struct Users {
    users: Vec<User>,
}
otter_core::impl_json_object! {
    for Users (allow_unknown) {
        req "users" => users: Vec<User>,
    }
}
struct WireDirectory {
    targets: Vec<WireTarget>,
    peer_directory: PeerDirectory,
    groups: Vec<Group>,
    friends: Users,
}
otter_core::impl_json_object! {
    for WireDirectory (allow_unknown) {
        req "targets" => targets: Vec<WireTarget>,
        req "peerDirectory" => peer_directory: PeerDirectory,
        req "groups" => groups: Vec<Group>,
        req "friends" => friends: Users,
    }
}
struct PeerDirectory {
    status: Status,
}
otter_core::impl_json_object! {
    for PeerDirectory (allow_unknown) {
        req "status" => status: Status,
    }
}
struct WireTarget {
    device_id: String,
    name: String,
    policy: Policy,
    route: routes::Wire,
}
impl<'de> Deserialize<'de> for WireTarget {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;
        struct Base {
            device_id: String,
            name: String,
            policy: Policy,
        }
        otter_core::impl_json_object! {
            for Base (allow_unknown) {
                req "deviceId" => device_id: String,
                req "name" => name: String,
                req "policy" => policy: Policy,
            }
        }
        let raw = <&'de serde_json::value::RawValue>::deserialize(deserializer)?;
        let s = raw.get();
        let base: Base = serde_json::from_str(s).map_err(D::Error::custom)?;
        let route: routes::Wire = serde_json::from_str(s).map_err(D::Error::custom)?;
        Ok(Self {
            device_id: base.device_id,
            name: base.name,
            policy: base.policy,
            route,
        })
    }
}
impl Directory {
    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn targets(&self) -> &[Target] {
        &self.targets
    }
    pub fn status(&self) -> Status {
        self.status
    }
    pub fn groups(&self) -> Option<&[Group]> {
        self.groups.as_deref()
    }
    pub fn users(&self) -> &[User] {
        &self.users
    }
    pub fn parse(bytes: &[u8], origin: &str) -> Result<Self, Error> {
        if bytes.len() > MAX_JSON {
            return Err(Error::Limit);
        }
        let origin = envelope::canonical_origin(origin)?;
        let wire: WireDirectory = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Json)?;
        if wire.targets.len() > MAX_TARGETS || wire.groups.len() > MAX_GROUPS {
            return Err(Error::Limit);
        }
        let mut ids = HashSet::new();
        let mut targets = Vec::with_capacity(wire.targets.len());
        for target in wire.targets {
            if !envelope::identifier(&target.device_id) || !name_valid(&target.name, 1024, true) {
                return Err(Error::Entry);
            }
            if !ids.insert(target.device_id.clone()) {
                return Err(Error::Duplicate);
            }
            targets.push(Target {
                route: target.route.validate(&target.device_id)?,
                id: target.device_id,
                name: target.name,
                policy: target.policy,
            });
        }
        let mut groups = HashSet::new();
        for group in &wire.groups {
            if !envelope::identifier(&group.group_id)
                || !name_valid(&group.name, 128, false)
                || group.target_ids.len() > MAX_TARGETS
                || group.unavailable_count > MAX_TARGETS - group.target_ids.len()
                || group.target_ids.iter().any(|id| !ids.contains(id))
            {
                return Err(Error::Entry);
            }
            if !groups.insert(&group.group_id)
                || group.target_ids.iter().collect::<HashSet<_>>().len() != group.target_ids.len()
            {
                return Err(Error::Duplicate);
            }
        }
        let users = wire.friends.users;
        let mut user_ids = HashSet::new();
        if users.len() > 34 {
            return Err(Error::Limit);
        }
        for user in &users {
            if !envelope::identifier(&user.user_id)
                || !user_ids.insert(&user.user_id)
                || !name_valid(&user.name, 256, false)
                || !name_valid(&user.account_id, 256, false)
                || envelope::canonical_origin(&user.issuer).as_ref() != Ok(&user.issuer)
                || user.target_ids.len() > MAX_TARGETS
                || user.target_ids.iter().any(|id| !ids.contains(id))
                || user.target_ids.iter().collect::<HashSet<_>>().len() != user.target_ids.len()
            {
                return Err(Error::Entry);
            }
        }
        Ok(Self {
            origin,
            targets,
            status: wire.peer_directory.status,
            groups: Some(wire.groups),
            users,
        })
    }
}
fn name_valid(value: &str, limit: usize, empty: bool) -> bool {
    (empty || !value.is_empty()) && value.len() <= limit && !value.chars().any(char::is_control)
}
#[cfg(any(test, feature = "test-support"))]
#[path = "projection_targets_tests.rs"]
pub mod tests;
