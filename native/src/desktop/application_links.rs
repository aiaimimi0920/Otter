//! Sole UI owner of workspace link changes; never mutate topology in popup menus' reentrant message loops.
use super::{chrome::LinkChange, Application};
#[path = "application_live_links.rs"]
mod live;
#[path = "application_live_unlink.rs"]
mod unlink;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "application_link_wipe_tests.rs"]
mod wipe_tests;
impl Application {
    fn can_remove_link(
        &self,
        unit: &crate::workspace_id::UnitId,
        request: &crate::desktop::link_menu::Request,
    ) -> bool {
        request.topology.matches(&self.workspace)
            && (request.link.from_unit == *unit || request.link.to_unit == *unit)
            && self.workspace.links().contains(&request.link)
            && !self.link_owner_blocked(&request.link.from_unit)
            && !self.link_owner_blocked(&request.link.to_unit)
    }
    pub(super) fn link_owner_blocked(&self, unit: &crate::workspace_id::UnitId) -> bool {
        if self
            .workspace
            .group_of(unit)
            .is_some_and(|group| group.locked)
        {
            return true;
        }
        if let Some(doc) = self.documents.iter().find(|doc| &doc.state.unit_id == unit) {
            // The UI owner dispatches no messages during this short borrow; query HWND liveness only, without invoking window procedures.
            return !unsafe { doc.is_alive() }
                || doc.state.group_locked.get()
                || doc.state.group_hidden.get()
                || doc.state.pending_adoption.borrow().is_some()
                || doc.state.file_dialog.get();
        }
        !self.live_sessions.iter().any(|session| {
            session.unit_id() == unit
                && session.is_alive()
                && session.belongs_to(&self.workspace)
                && !session.group_input_blocked()
        })
    }
    pub(super) fn sync_link_menus(&self) {
        let existing = self
            .documents
            .first()
            .and_then(|doc| doc.state.link_catalog.borrow().clone());
        let catalog = existing
            .filter(|catalog| {
                catalog.matches(&self.documents, &self.live_sessions, &self.workspace)
            })
            .unwrap_or_else(|| {
                crate::desktop::link_catalog::Catalog::capture(
                    &self.documents,
                    &self.live_sessions,
                    &self.workspace,
                )
            });
        for document in &self.documents {
            *document.state.link_catalog.borrow_mut() = Some(catalog.clone());
            let mut menu = document.state.link_menu.borrow_mut();
            if menu
                .as_ref()
                .is_some_and(|menu| menu.topology.matches(&self.workspace))
            {
                continue;
            }
            document
                .state
                .execution_results
                .borrow_mut()
                .retire_rewired_wipe(self.workspace.links());
            *menu = Some(crate::desktop::link_menu::Snapshot::capture(
                &self.workspace,
                &document.state.unit_id,
            ));
        }
    }
    pub(super) fn pending_link_changes(&mut self) {
        if self.modals.blocked() {
            return;
        }
        for document in &self.documents {
            let Some(request) = document.state.link_request.borrow_mut().take() else {
                continue;
            };
            if !document.state.group_locked.get()
                && self.can_remove_link(&document.state.unit_id, &request)
            {
                self.workspace.remove_link(&request.link.id);
            }
        }
        let requests: Vec<_> = self
            .documents
            .iter()
            .filter_map(|document| {
                document
                    .state
                    .link_creation
                    .borrow_mut()
                    .take()
                    .filter(|request| request.link.to_unit == document.state.unit_id)
            })
            .collect();
        let chrome = self.chrome.take();
        for request in requests {
            self.apply_link_creation(request);
        }
        match chrome {
            Some(LinkChange::Connect(request)) => self.apply_link_creation(request),
            Some(LinkChange::Disconnect { catalog, from, to }) => {
                self.apply_link_disconnection(&catalog, from, to);
            }
            None => (),
        }
        // Subsequent cancel_requested_executions retires old executions by topology credentials; do not create a separate cancellation policy.
        unsafe {
            self.process_live_unlink_requests();
            self.process_live_link_requests();
        }
        self.sync_link_menus();
        unsafe {
            self.process_port_settings();
        }
    }
    pub(super) fn apply_link_creation(&mut self, request: crate::desktop::link_catalog::Creation) {
        if !request
            .catalog
            .matches(&self.documents, &self.live_sessions, &self.workspace)
            || !request.catalog.permits(&request.link)
            || [&request.link.from_unit, &request.link.to_unit]
                .iter()
                .any(|id| self.link_owner_blocked(id))
        {
            return;
        }
        if let Err(error) = self.connect_user_link(request.link) {
            eprintln!("Link creation rejected: {error:?}");
        }
    }
    fn apply_link_disconnection(
        &mut self,
        catalog: &crate::desktop::link_catalog::Catalog,
        (source, output): (usize, usize),
        (target, input): (usize, usize),
    ) {
        if !catalog.matches(&self.documents, &self.live_sessions, &self.workspace) {
            return;
        }
        let (Some(source), Some(target)) =
            (catalog.endpoints.get(source), catalog.endpoints.get(target))
        else {
            return;
        };
        let (Some(output), Some(input)) = (source.outputs.get(output), target.inputs.get(input))
        else {
            return;
        };
        if self.link_owner_blocked(&source.unit) || self.link_owner_blocked(&target.unit) {
            return;
        }
        // Resolve against the same topology that rendered the dragged edge.
        if let Some(link) = self.workspace.links().iter().find(|link| {
            link.from_unit == source.unit
                && link.from_port == *output
                && link.to_unit == target.unit
                && link.to_port == *input
        }) {
            let id = link.id.clone();
            self.workspace.remove_link(&id);
        }
    }
    fn connect_user_link(
        &mut self,
        link: crate::workspace::Link,
    ) -> std::result::Result<(), crate::workspace::Error> {
        self.workspace.connect(link)?;
        // connect appends the admitted edge, even when it replaces an input.
        let current = self.workspace.links().last().expect("connected edge");
        unsafe { self.propagate_wipe_link(current) };
        Ok(())
    }
}
