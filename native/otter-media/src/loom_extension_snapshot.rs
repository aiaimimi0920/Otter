//! Extension-catalog trust boundary: mainline budgets, scope ownership, and when conditions; the snapshot itself does not authorize resource reads.
use crate::extension_when::{Context, Predicate};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    io::{self, Write},
};
pub const PROTOCOL: &str = "loom.extension.v1";
pub const API: &str = "1.0";
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_INTEGER: u64 = 9_007_199_254_740_991;
const LISTS: [&str; 11] = [
    "commands",
    "shortcuts",
    "menus",
    "settings",
    "dataTypes",
    "renderers",
    "unitOverlays",
    "backgroundTasks",
    "resourceProviders",
    "diagnostics",
    "eventSubscriptions",
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Budget,
    Encoding,
    Protocol,
    Identity,
    Scope,
    Predicate,
    Permission,
}
#[derive(PartialEq, Eq)]
enum Trust {
    Trusted,
    UnsignedDeveloper,
    Revoked,
    Untrusted,
}
otter_core::impl_json_enum! {
    for Trust {
        "trusted" => Trusted,
        "unsigned_developer" => UnsignedDeveloper,
        "revoked" => Revoked,
        "untrusted" => Untrusted,
    }
}
struct Plugin {
    id: String,
    version: String,
    package_digest: String,
    trust_status: Trust,
    permission_grant_digest: String,
    effective_permissions: Vec<String>,
    scope_id: String,
}
otter_core::impl_json_object! {
    for Plugin (deny_unknown) {
        req "id" => id: String,
        req "version" => version: String,
        req "packageDigest" => package_digest: String,
        req "trustStatus" => trust_status: Trust,
        req "permissionGrantDigest" => permission_grant_digest: String,
        def "effectivePermissions" => effective_permissions: Vec<String> [with permissions],
        req "scopeId" => scope_id: String,
    }
}
struct Contribution {
    id: String,
    plugin_id: String,
    scope_id: String,
    title: Option<String>,
    command_id: Option<String>,
    when: Option<String>,
    placement: Option<String>,
    order: Option<i32>,
    payload: Option<Value>,
    predicate: Option<Predicate>,
}
otter_core::impl_json_object! {
    for Contribution (deny_unknown) {
        req "id" => id: String,
        req "pluginId" => plugin_id: String,
        req "scopeId" => scope_id: String,
        def "title" => title: Option<String> [seed otter_core::json_obj::SomeValue::<String>::new()],
        def "commandId" => command_id: Option<String> [seed otter_core::json_obj::SomeValue::<String>::new()],
        def "when" => when: Option<String> [seed otter_core::json_obj::SomeValue::<String>::new()],
        def "placement" => placement: Option<String> [seed otter_core::json_obj::SomeValue::<String>::new()],
        def "order" => order: Option<i32> [seed otter_core::json_obj::SomeValue::<i32>::new()],
        def "payload" => payload: Option<Value>,
    }
    skip { predicate }
}
struct Wire {
    protocol: String,
    api_version: String,
    generation: u64,
    plugins: Vec<Plugin>,
    contributions: HashMap<String, Vec<Contribution>>,
}
otter_core::impl_json_object! {
    for Wire (deny_unknown) {
        req "protocol" => protocol: String,
        req "apiVersion" => api_version: String,
        req "generation" => generation: u64,
        req "plugins" => plugins: Vec<Plugin>,
        req "contributions" => contributions: HashMap<String, Vec<Contribution>>,
    }
}
pub struct Snapshot(Wire, [u8; 32]);
#[path = "loom_extension_declarations.rs"]
pub mod declarations;
pub use declarations::{Declaration, Owner};
#[path = "loom_extension_shortcuts.rs"]
pub mod shortcuts;
pub use shortcuts::{Chord, Shortcut};
#[path = "loom_extension_toolbar.rs"]
pub mod toolbar;
#[cfg(any(test, feature = "test-support"))]
pub use toolbar::tests::fixture as toolbar_fixture;
pub use toolbar::ToolbarItem;
pub struct Command<'a> {
    owner: &'a Plugin,
    contribution: &'a Contribution,
}
pub fn text(value: &str, max: usize) -> bool {
    !value.is_empty() && value.encode_utf16().count() <= max
}
fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn permissions<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Ok(<Option<Vec<String>> as serde::Deserialize>::deserialize(d)?.unwrap_or_default())
}
// Feed the same compact JSON byte stream to SHA-256 without storing it a second time.
struct CatalogDigest {
    context: ring::digest::Context,
    remaining: Option<usize>,
}
impl Write for CatalogDigest {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.remaining = self.remaining.and_then(|n| n.checked_sub(bytes.len()));
        if self.remaining.is_none() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.context.update(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn compact_fingerprint(bytes: &[u8]) -> Result<[u8; 32], Error> {
    let value: Value = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Encoding)?;
    let mut digest = CatalogDigest {
        context: ring::digest::Context::new(&ring::digest::SHA256),
        remaining: Some(MAX_BYTES),
    };
    crate::json_utf8::to_dyn_writer(&mut digest, &value).map_err(|_| match digest.remaining {
        None => Error::Budget,
        Some(_) => Error::Encoding,
    })?;
    Ok(digest.context.finish().as_ref().try_into().unwrap())
}
impl Snapshot {
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        // Limit wire input first, then check the compact snapshot byte budget corresponding to JSON.stringify.
        if bytes.len() > 64 * 1024 * 1024 {
            return Err(Error::Budget);
        }
        let fingerprint = compact_fingerprint(bytes)?;
        // The original bytes retain duplicate typed fields that Value would collapse.
        let mut result = Self(
            crate::json_utf8::from_slice(bytes).map_err(|_| Error::Encoding)?,
            fingerprint,
        );
        let version: Vec<_> = result.0.api_version.split('.').collect();
        if result.0.protocol != PROTOCOL
            || version.len() != 2
            || version[0] != "1"
            || version[1].is_empty()
            || !version[1].bytes().all(|b| b.is_ascii_digit())
            || !text(&result.0.api_version, 32)
            || result.0.generation > MAX_INTEGER
        {
            return Err(Error::Protocol);
        }
        result.validate()?;
        Ok(result)
    }
    fn validate(&mut self) -> Result<(), Error> {
        if self.0.plugins.len() > 128
            || self.0.contributions.len() != LISTS.len()
            || LISTS
                .iter()
                .any(|key| !self.0.contributions.contains_key(*key))
        {
            return Err(Error::Budget);
        }
        let mut scopes = HashMap::new();
        for plugin in &self.0.plugins {
            if !text(&plugin.id, 384)
                || !text(&plugin.version, 128)
                || !text(&plugin.scope_id, 384)
                || !digest(&plugin.package_digest)
                || !digest(&plugin.permission_grant_digest)
                || scopes
                    .insert(plugin.id.as_str(), plugin.scope_id.as_str())
                    .is_some()
            {
                return Err(Error::Identity);
            }
            let mut permissions = HashSet::new();
            if plugin.effective_permissions.len() > 64
                || plugin
                    .effective_permissions
                    .iter()
                    .any(|p| !text(p, 128) || !permissions.insert(p))
            {
                return Err(Error::Permission);
            }
        }
        let mut ids = HashSet::new();
        let mut total = 0;
        for list in self.0.contributions.values_mut() {
            total += list.len();
            if list.len() > 256 || total > 2048 {
                return Err(Error::Budget);
            }
            for item in list {
                if !text(&item.id, 384)
                    || !text(&item.plugin_id, 384)
                    || !text(&item.scope_id, 384)
                    || !ids.insert(item.id.to_lowercase())
                    || item.order.is_some_and(|v| !(-10000..=10000).contains(&v))
                    || [
                        (item.title.as_deref(), 128),
                        (item.command_id.as_deref(), 384),
                        (item.when.as_deref(), 2048),
                        (item.placement.as_deref(), 128),
                    ]
                    .iter()
                    .any(|(value, max)| value.is_some_and(|s| !text(s, *max)))
                {
                    return Err(Error::Identity);
                }
                if scopes.get(item.plugin_id.as_str()).copied() != Some(item.scope_id.as_str()) {
                    return Err(Error::Scope);
                }
                item.predicate =
                    Some(Predicate::compile(item.when.as_deref()).map_err(|_| Error::Predicate)?);
            }
        }
        Ok(())
    }
    pub fn generation(&self) -> u64 {
        self.0.generation
    }
    /// A separate execution connection must match the catalog's complete provenance, not just a generation that may be reused after daemon restart.
    pub fn same_catalog(&self, other: &Self) -> bool {
        self.1 == other.1
    }
    pub fn command(&self, id: &str, context: &Context<'_>) -> Option<Command<'_>> {
        let contribution = self.0.contributions["commands"]
            .iter()
            .rev()
            .find(|item| item.command_id.as_deref().unwrap_or(&item.id) == id)?;
        let owner = self.0.plugins.iter().find(|owner| {
            owner.id == contribution.plugin_id
                && owner.scope_id == contribution.scope_id
                && owner.trust_status == Trust::Trusted
        })?;
        contribution
            .predicate
            .as_ref()
            .unwrap()
            .evaluate(context)
            .then_some(Command {
                owner,
                contribution,
            })
    }
}
impl Command<'_> {
    pub fn id(&self) -> &str {
        self.contribution
            .command_id
            .as_deref()
            .unwrap_or(&self.contribution.id)
    }
    pub fn plugin(&self) -> &str {
        &self.owner.id
    }
    pub fn scope(&self) -> &str {
        &self.owner.scope_id
    }
    pub fn payload(&self) -> Option<&serde_json::Map<String, Value>> {
        self.contribution.payload()
    }
    /// Declared permissions must be covered by a valid grant in the same scope; no resource permission is issued here.
    pub fn permits(&self, permission: &str) -> bool {
        self.permissions()
            .is_some_and(|items| items.contains(&permission))
    }
    pub fn permissions(&self) -> Option<Vec<&str>> {
        let items = self.payload()?.get("permissions")?.as_array()?;
        if items.len() > 64 {
            return None;
        }
        items
            .iter()
            .map(|item| {
                item.as_str().filter(|s| {
                    text(s, 128)
                        && self
                            .owner
                            .effective_permissions
                            .iter()
                            .any(|granted| granted.as_str() == *s)
                })
            })
            .collect()
    }
}
impl Contribution {
    fn payload(&self) -> Option<&serde_json::Map<String, Value>> {
        let outer = self.payload.as_ref()?.as_object()?;
        if outer.contains_key("schema") && outer.contains_key("payload") {
            if let Some(nested) = outer["payload"].as_object() {
                return Some(nested);
            }
        }
        Some(outer)
    }
}
#[cfg(any(test, feature = "test-support"))]
#[path = "loom_extension_snapshot_tests.rs"]
pub mod tests;
