//! Baseline session-topology adapter with fields aligned to SessionSticker/Link/Group; no image/editor or disk-write responsibility.
use crate::{
    workspace::{Error as ModelError, Group, Link, Workspace, MAX_LINKS, MAX_UNITS},
    workspace_id::UnitId,
};
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Sticker {
    pub id: String,
    pub group_id: Option<String>,
}
otter_core::impl_json_object! {
    for Sticker (allow_unknown) {
        req "id" => id: String,
        def "groupId" => group_id: Option<String>,
    }
}
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionLink {
    pub id: String,
    pub from_unit_id: String,
    pub from_port_id: String,
    pub to_unit_id: String,
    pub to_port_id: String,
}
otter_core::impl_json_object! {
    for SessionLink (allow_unknown) {
        req "id" => id: String,
        req "fromUnitId" => from_unit_id: String,
        req "fromPortId" => from_port_id: String,
        req "toUnitId" => to_unit_id: String,
        req "toPortId" => to_port_id: String,
    }
}
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SessionGroup {
    pub id: String,
    pub name: String,
    pub hidden: bool,
    pub locked: bool,
}
otter_core::impl_json_object! {
    for SessionGroup (allow_unknown) {
        req "id" => id: String,
        req "name" => name: String,
        def "hidden" => hidden: bool,
        def "locked" => locked: bool,
    }
}
/// Topology slice only; serializing it over a complete old session would lose fields such as images/annotations.
#[derive(Debug, Clone, PartialEq)]
pub struct Topology {
    pub stickers: Vec<Sticker>,
    pub links: Vec<SessionLink>,
    pub groups: Vec<SessionGroup>,
}
#[derive(Debug, PartialEq)]
pub enum Error {
    Identity,
    DuplicateGroup,
    Model(ModelError),
}
impl From<ModelError> for Error {
    fn from(value: ModelError) -> Self {
        Self::Model(value)
    }
}
fn id(value: &str) -> Result<UnitId, Error> {
    UnitId::parse(value).ok_or(Error::Identity)
}

impl Topology {
    pub fn capture(workspace: &Workspace) -> Self {
        Self {
            stickers: workspace
                .units()
                .iter()
                .map(|unit| Sticker {
                    id: unit.as_str().into(),
                    group_id: workspace
                        .group_of(unit)
                        .map(|group| group.id.as_str().into()),
                })
                .collect(),
            links: workspace
                .links()
                .iter()
                .map(|link| SessionLink {
                    id: link.id.as_str().into(),
                    from_unit_id: link.from_unit.as_str().into(),
                    from_port_id: link.from_port.clone(),
                    to_unit_id: link.to_unit.as_str().into(),
                    to_port_id: link.to_port.clone(),
                })
                .collect(),
            groups: workspace
                .groups()
                .iter()
                .map(|group| SessionGroup {
                    id: group.id.as_str().into(),
                    name: group.name.clone(),
                    hidden: group.hidden,
                    locked: group.locked,
                })
                .collect(),
        }
    }
    /// Fully construct an independent candidate first. Callers must also validate other session resources, swapping the current workspace only after everything succeeds.
    pub fn restore(&self) -> Result<Workspace, Error> {
        if self.stickers.len() > MAX_UNITS
            || self.groups.len() > MAX_UNITS
            || self.links.len() > MAX_LINKS
        {
            return Err(ModelError::Capacity.into());
        }
        let mut workspace = Workspace::default();
        let units = self
            .stickers
            .iter()
            .map(|sticker| id(&sticker.id))
            .collect::<Result<Vec<_>, _>>()?;
        workspace.add_units(units)?;
        for group in &self.groups {
            if group.name.is_empty()
                || group.name.len() > 256
                || group.name.chars().any(char::is_control)
            {
                return Err(ModelError::InvalidName.into());
            }
            let group_id = id(&group.id)?;
            if workspace.groups().iter().any(|value| value.id == group_id) {
                return Err(Error::DuplicateGroup);
            }
            workspace.upsert_group(Group {
                id: group_id,
                name: group.name.clone(),
                hidden: group.hidden,
                locked: group.locked,
            })?;
        }
        for sticker in &self.stickers {
            if let Some(group) = &sticker.group_id {
                workspace.assign_group(&[id(&sticker.id)?], Some(&id(group)?))?;
            }
        }
        for link in &self.links {
            if [&link.from_port_id, &link.to_port_id].iter().any(|port| {
                port.is_empty() || port.len() > 256 || port.chars().any(char::is_control)
            }) {
                return Err(ModelError::InvalidPort.into());
            }
            // Restoration is not interactive connect: retain legacy session edge order/identity without rewriting data using single-input replacement rules.
            workspace.add_link(Link {
                id: id(&link.id)?,
                from_unit: id(&link.from_unit_id)?,
                from_port: link.from_port_id.clone(),
                to_unit: id(&link.to_unit_id)?,
                to_port: link.to_port_id.clone(),
            })?;
        }
        Ok(workspace)
    }
}

#[cfg(test)]
#[path = "workspace_session_tests.rs"]
mod tests;
