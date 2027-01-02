//! Only the application loop accesses the authorization owner; shared menu state provides only bounded requests and credential-free results.
use super::*;
use crate::{
    desktop::device_authorization_ui::Request,
    device_authorization_config::{Action, Config},
    device_authorization_runtime::Task,
};
#[path = "application_authorization_events.rs"]
mod events;
#[path = "application_authorization_requests.rs"]
mod requests;

// Erase the caller's closure type before it fans out into the projection and
// Live pumps. The lookup borrows its caller's state for this turn only.
pub(super) type ConfigLookup<'a> =
    dyn FnMut(&str) -> std::result::Result<Config, crate::device_authorization_config::Error> + 'a;

impl Application {
    pub(super) fn process_authorization(&mut self) {
        if !crate::elevation_status::allows_desktop_integrations() {
            self.shutdown_loom_compute();
            self.authorization.borrow_mut().request = None;
            return;
        }
        let stop_preference_failed = self.process_local_loom();
        self.process_authorization_with_projection_status(
            &mut Config::from_env,
            stop_preference_failed,
        );
        self.process_loom_compute();
    }
    #[cfg(test)]
    pub(super) fn process_authorization_with_projection(
        &mut self,
        mut config: impl FnMut(
            &str,
        )
            -> std::result::Result<Config, crate::device_authorization_config::Error>,
    ) {
        self.process_authorization_with_projection_status(&mut config, false);
    }
    fn sync_projection_recovery(&mut self) {
        self.projection_profile.sync(
            &mut self.authorization.borrow_mut().projection.recovery,
            |ticket| self.projection_checkpoint_inclusion(ticket).is_some(),
        );
    }

    fn process_authorization_with_projection_status(
        &mut self,
        mut config: &mut ConfigLookup<'_>,
        stop_preference_failed: bool,
    ) {
        self.poll_authorization_front(&mut config);
        let has_request = {
            let mut view = self.authorization.borrow_mut();
            if view.request.is_none() {
                events::refresh(&mut self.authorization_owner, &mut view);
                false
            } else {
                true
            }
        };
        if has_request {
            self.dispatch_authorization_request(stop_preference_failed, &mut config);
        }
        self.poll_authorization_projections(&mut config);
    }

    #[inline(never)]
    fn poll_authorization_front(
        &mut self,
        config: &mut impl FnMut(
            &str,
        ) -> std::result::Result<
            Config,
            crate::device_authorization_config::Error,
        >,
    ) {
        unsafe {
            self.process_account_projection();
        }
        self.projection_profile.poll();
        self.live_viewer_requests(config);
        unsafe {
            self.projection_edit_requests(config);
        }
        self.process_projection_policy();
        self.sync_projection_recovery();
    }

    #[cold]
    #[inline(never)]
    fn dispatch_authorization_request(
        &mut self,
        stop_preference_failed: bool,
        mut config: &mut impl FnMut(
            &str,
        ) -> std::result::Result<
            Config,
            crate::device_authorization_config::Error,
        >,
    ) {
        let resume = {
            let mut view = self.authorization.borrow_mut();
            if matches!(view.request, Some(Request::ResumeSurface(_))) {
                match view.request.take() {
                    Some(Request::ResumeSurface(id)) => Some(id),
                    _ => unreachable!(),
                }
            } else {
                None
            }
        };
        if let Some(id) = resume {
            self.resume_surface_batch(&id);
        }
        // Dialogs must not hold View's RefCell borrow across message-loop turns.
        let confirmation = {
            let mut view = self.authorization.borrow_mut();
            if matches!(view.request, Some(Request::ConfirmSurface(_))) {
                match view.request.take() {
                    Some(Request::ConfirmSurface(id)) => Some(id),
                    _ => unreachable!(),
                }
            } else {
                None
            }
        };
        if let Some(id) = confirmation {
            if !self.confirm_surface_batch(&id) {
                self.confirm_surface_event(&id);
            }
        }
        let display = {
            let mut view = self.authorization.borrow_mut();
            if matches!(
                view.request,
                Some(Request::Projection(
                    crate::desktop::device_authorization_ui::projection::Request::Display(_)
                ))
            ) {
                match view.request.take() {
                    Some(Request::Projection(
                        crate::desktop::device_authorization_ui::projection::Request::Display(
                            ticket,
                        ),
                    )) => Some(ticket),
                    _ => unreachable!(),
                }
            } else {
                None
            }
        };
        if let Some(ticket) = display {
            unsafe {
                self.start_projection_display_recovery(ticket, &mut config);
            }
        }
        // Scope may allocate a persistent identity once for an old workspace; do not retain View's RefCell borrow across this step.
        let receive_kind = {
            let view = self.authorization.borrow();
            match &view.request {
                Some(Request::Projection(
                    crate::desktop::device_authorization_ui::projection::Request::Reattach(entry),
                )) if !self
                    .workspace
                    .units()
                    .iter()
                    .any(|unit| unit.as_str() == entry.receiver_unit_id()) =>
                {
                    Some(true)
                }
                Some(Request::Projection(
                    crate::desktop::device_authorization_ui::projection::Request::Reattach(_),
                )) => None,
                Some(Request::Projection(_)) => Some(false),
                _ => None,
            }
        };
        let receive_scope = unsafe {
            match receive_kind {
                Some(true) => super::projection::receive::Scope::capture_existing(self).ok(),
                Some(false) => super::projection::receive::Scope::capture(self).ok(),
                None => None,
            }
        };
        self.projection_sender_requests(&mut config);
        let invalidate_sender = {
            let view = self.authorization.borrow();
            matches!(view.request, Some(Request::Cancel | Request::Start(_)))
                || matches!(&view.request, Some(Request::Select(origin)) if view.origin.as_ref() != Some(origin))
        };
        if invalidate_sender {
            self.stop_projection_sender();
        }
        // Release the View borrow before consuming OpenArt; the local chain uses an explicit HTTPS origin, not the old remote attach path.
        let local_request = {
            let mut view = self.authorization.borrow_mut();
            if !view.closed && matches!(view.request, Some(Request::OpenArt { .. })) {
                match view.request.take() {
                    Some(Request::OpenArt { art, node }) => Some((view.origin.clone(), art, node)),
                    _ => unreachable!(),
                }
            } else {
                None
            }
        };
        if let Some((origin, art, node)) = local_request {
            let result = origin
                .ok_or_else(|| crate::ui_text::text("app-service-not-selected").to_owned())
                .and_then(|origin| {
                    let configuration = config(&origin)
                        .map_err(|_| crate::ui_text::text("app-art-service-invalid").to_owned())?;
                    self.open_local_art(&origin, art, &node, configuration)
                });
            let mut view = self.authorization.borrow_mut();
            view.mount_busy = self.remote_sessions.attaching() || self.local_arts.busy();
            view.status = match result {
                Ok(()) => crate::ui_text::text("app-art-opening-locally").into(),
                Err(error) => error,
            };
        }
        let retire_local = {
            let view = self.authorization.borrow();
            matches!(&view.request, Some(Request::Cancel | Request::Start(_)))
                || matches!(&view.request,Some(Request::Select(origin)) if view.origin.as_ref()!=Some(origin))
        };
        // Existing offline leases are not part of Device sessions; explicit authorization/clearing/service changes must stop local HWNDs without a view borrow.
        if retire_local {
            self.local_arts.reset();
            self.remote_sessions.cancel_viewers();
        }
        let pending_request = {
            let mut view = self.authorization.borrow_mut();
            // Consume revocation/switches before collecting completed results; an old request cannot overwrite a new selection even if already complete.
            let req = view.request.take().filter(|_| !view.closed);
            if req.is_none() {
                events::refresh(&mut self.authorization_owner, &mut view);
            }
            req
        };
        if let Some(request) = pending_request {
            self.consume_authorization_view_request(
                request,
                receive_scope,
                stop_preference_failed,
                &mut config,
            );
        }
    }

    #[inline(never)]
    fn poll_authorization_projections(
        &mut self,
        config: &mut impl FnMut(
            &str,
        ) -> std::result::Result<
            Config,
            crate::device_authorization_config::Error,
        >,
    ) {
        self.poll_projection_inbox();
        unsafe {
            self.poll_projection_sender(config);
        }
        self.poll_projection_receive(config);
        unsafe {
            self.poll_projection_edit(config);
        }
        let now = std::time::Instant::now();
        self.poll_projection_cleanup(now);
        // An overdue inbox gets the shared slot before another background unlink retry.
        unsafe { self.process_projection_automatic(config, now) };
        self.dispatch_projection_cleanup(config, now);
        unsafe { self.process_projection_sync(config, std::time::Instant::now()) };
        self.refresh_projection_targets(config);
        self.sync_projection_recovery();
        unsafe {
            crate::desktop::device_authorization_ui::share::refresh(&self.authorization);
        }
    }
}

#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-live",
        feature = "test-loom"
    )
))]
#[path = "application_authorization_tests.rs"]
mod tests;
