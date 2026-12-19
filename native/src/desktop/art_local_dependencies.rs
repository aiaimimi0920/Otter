//! Local Art input-topology evidence; retain only bounded identities/edges, no pixels, and do not retire on unrelated node edits.
use crate::{
    workspace::{IdentityStamp, Link, Workspace},
    workspace_id::UnitId,
};

pub(super) struct Stamp {
    identity: IdentityStamp,
    target: UnitId,
    upstream: Vec<UnitId>,
    links: Vec<Link>,
}
impl Stamp {
    pub(super) fn capture(workspace: &Workspace, target: &UnitId) -> Result<Self, &'static str> {
        let upstream = workspace
            .upstream_units(target)
            .map_err(|_| crate::ui_text::text("integration-art-input-graph-invalid"))?;
        let mut units = Vec::new();
        units
            .try_reserve_exact(upstream.len())
            .map_err(|_| crate::ui_text::text("integration-art-input-id-failed"))?;
        units.extend(upstream.into_iter().cloned());
        // Sort only member indices; edge evidence retains the original workspace order.
        let mut keys: Vec<(u64, &str, usize)> = units
            .iter()
            .enumerate()
            .map(|(i, u)| (0, u.as_str(), i))
            .collect();
        otter_core::sort::by_u64_str(&mut keys);
        let mut order: Vec<usize> = keys.into_iter().map(|(_, _, i)| i).collect();
        otter_core::sort::apply_permutation(&mut units, &mut order);
        let count = workspace
            .links()
            .iter()
            .filter(|link| units.binary_search(&link.to_unit).is_ok())
            .count();
        let mut links = Vec::new();
        links
            .try_reserve_exact(count)
            .map_err(|_| crate::ui_text::text("integration-art-input-link-failed"))?;
        links.extend(
            workspace
                .links()
                .iter()
                .filter(|link| units.binary_search(&link.to_unit).is_ok())
                .cloned(),
        );
        Ok(Self {
            identity: workspace.identity_stamp(),
            target: target.clone(),
            upstream: units,
            links,
        })
    }
    pub(super) fn matches(&self, workspace: &Workspace) -> bool {
        if !self.identity.matches(workspace)
            || !workspace.contains(&self.target)
            || self.upstream.iter().any(|unit| !workspace.contains(unit))
        {
            return false;
        }
        // A new edge that makes more upstream nodes reachable must first enter the original reachable set; no traversal-queue reallocation is needed during UI polling.
        let mut current = workspace
            .links()
            .iter()
            .filter(|link| self.upstream.binary_search(&link.to_unit).is_ok());
        self.links
            .iter()
            .all(|expected| current.next() == Some(expected))
            && current.next().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(value: &str) -> UnitId {
        UnitId::parse(value).unwrap()
    }
    fn graph() -> Workspace {
        let mut workspace = Workspace::with_initial(id("source"));
        workspace
            .add_units([id("middle"), id("target"), id("other")])
            .unwrap();
        workspace
            .connect(Link {
                id: id("a"),
                from_unit: id("source"),
                from_port: "output".into(),
                to_unit: id("middle"),
                to_port: "input".into(),
            })
            .unwrap();
        workspace
            .connect(Link {
                id: id("b"),
                from_unit: id("middle"),
                from_port: "output".into(),
                to_unit: id("target"),
                to_port: "input_image".into(),
            })
            .unwrap();
        workspace
    }
    #[test]
    fn unrelated_nodes_and_outgoing_links_do_not_retire_the_input_owner() {
        let mut workspace = graph();
        let stamp = Stamp::capture(&workspace, &id("target")).unwrap();
        workspace.add_units([id("new")]).unwrap();
        workspace
            .connect(Link {
                id: id("unrelated"),
                from_unit: id("target"),
                from_port: "output".into(),
                to_unit: id("new"),
                to_port: "input".into(),
            })
            .unwrap();
        assert!(stamp.matches(&workspace));
    }
    #[test]
    fn new_transitive_input_and_replaced_workspace_reject_old_execution() {
        let mut workspace = graph();
        let stamp = Stamp::capture(&workspace, &id("target")).unwrap();
        assert!(stamp.matches(&workspace.clone()));
        assert!(!stamp.matches(&graph()));
        workspace
            .connect(Link {
                id: id("changed"),
                from_unit: id("other"),
                from_port: "output".into(),
                to_unit: id("middle"),
                to_port: "other".into(),
            })
            .unwrap();
        assert!(!stamp.matches(&workspace));
    }
    #[test]
    fn removed_upstream_or_target_and_unknown_target_are_rejected() {
        let mut workspace = graph();
        let stamp = Stamp::capture(&workspace, &id("target")).unwrap();
        workspace.retain_units(|unit| unit != &id("source"));
        assert!(!stamp.matches(&workspace));
        assert!(Stamp::capture(&workspace, &id("missing")).is_err());
    }
}
