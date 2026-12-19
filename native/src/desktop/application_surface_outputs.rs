//! Deliver committed outputs between currently authorized windows and Art nodes, without deleting receipts or downloading descriptor resources.
use super::*;
impl Application {
    pub(in crate::desktop::application) fn apply_surface_outputs(&mut self, now: u64) {
        let origin = {
            let view = self.authorization.borrow();
            if view.closed || view.busy || view.request.is_some() || self.exit_requested.get() {
                return;
            }
            view.origin.clone()
        };
        // One-shot attachment-owner registration precedes result consumption; ordinary delivery no longer performs initial binding/rebinding itself.
        for window in self.surface_windows.iter_mut() {
            if !window.result_binding_pending()
                || origin.as_deref() != Some(window.binding().origin())
            {
                continue;
            }
            let result = window.bind_node_results(now, |binding| {
                let view = self.authorization.borrow();
                if view.closed
                    || view.busy
                    || view.request.is_some()
                    || view.origin != origin
                    || self.exit_requested.get()
                {
                    return Ok(false);
                }
                drop(view);
                let Some(document) = self
                    .documents
                    .iter()
                    .find(|document| document.state.unit_id.as_str() == binding.node())
                else {
                    return Ok(false);
                };
                if !document.state.is_art() {
                    return Ok(false);
                }
                let mut results = document.state.execution_results.borrow_mut();
                results.bind_surface(binding).map_err(|error| {
                    windows::core::Error::new(
                        windows::Win32::Foundation::E_FAIL,
                        format!("Surface result binding rejected: {error:?}"),
                    )
                })?;
                Ok(true)
            });
            if let Err(error) = result {
                self.authorization.borrow_mut().status = crate::ui_text::format1(
                    "app-surface-binding-incomplete",
                    "error",
                    error.to_string(),
                );
            }
        }
        // With no new results, allocate no notification cache; reserve once before the first write for at most one notification per node.
        let mut changed = Vec::new();
        self.remote_sessions
            .visit_surface_outputs(|binding, commit, revision| {
                if origin.as_deref() != Some(binding.origin()) {
                    return;
                }
                let Some(window) = self
                    .surface_windows
                    .iter_mut()
                    .find(|window| window.binding() == binding)
                else {
                    return;
                };
                if window.refresh(now).is_err()
                    || !window.is_shown()
                    || window.stopped().is_some()
                    || window.snapshot_revision() != revision
                    || !window
                        .lifecycle()
                        .is_some_and(crate::surface_lifecycle_owner::Owner::confirmed_active)
                {
                    return;
                }
                // Borrow state after refresh to prevent RefCell conflicts from synchronous reentry during window closure.
                let view = self.authorization.borrow();
                if view.closed
                    || view.busy
                    || view.request.is_some()
                    || view.origin != origin
                    || self.exit_requested.get()
                {
                    return;
                }
                drop(view);
                let Some(document) = self
                    .documents
                    .iter()
                    .find(|document| document.state.unit_id.as_str() == binding.node())
                else {
                    return;
                };
                if !document.state.is_art() {
                    return;
                }
                let mut results = document.state.execution_results.borrow_mut();
                if results.has_surface_result(binding, commit.revision()) {
                    return;
                }
                if changed.capacity() == 0 && changed.try_reserve(self.documents.len()).is_err() {
                    self.authorization.borrow_mut().status =
                        crate::ui_text::text("app-surface-output-unprepared").into();
                    return;
                }
                match results.apply_surface_result(binding, commit) {
                    Ok(true) => {
                        if !changed.contains(&&document.state.unit_id) {
                            changed.push(&document.state.unit_id);
                        }
                    }
                    Ok(false) => {}
                    Err(error) => {
                        self.authorization.borrow_mut().status = crate::ui_text::format1(
                            "app-surface-output-not-applied",
                            "error",
                            format!("{error:?}"),
                        )
                    }
                }
            });
        // Release all result borrows before invoking existing propagation; execution admission still belongs to the main loop.
        for unit in changed {
            unsafe {
                self.propagate_result(unit);
            }
        }
    }
}
