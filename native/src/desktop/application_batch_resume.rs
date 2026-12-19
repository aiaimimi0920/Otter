//! Explicit menu continuation; recheck authorization/windows before execution, without reapproval, dialogs, or automatic prefix replay.
use super::*;
use crate::desktop::composition::relay::sessions::BatchResumeAction;
impl Application {
    pub(in crate::desktop::application) fn resume_surface_batch(&mut self, id: &str) {
        if self.modals.blocked() || self.exit_requested.get() {
            return;
        }
        let origin = {
            let view = self.authorization.borrow();
            if view.closed || view.busy || view.request.is_some() {
                return;
            }
            view.origin.clone()
        };
        let Some(origin) = origin else { return };
        let mut failure = None;
        let result = self.remote_sessions.dispatch_batch_resume(id, |receipt| {
            let prepared = (|| {
                let event = receipt
                    .events
                    .first()
                    .ok_or_else(|| Error::new(E_ABORT, "Empty Surface batch"))?;
                if event.binding().origin() != origin {
                    return Err(Error::new(E_ABORT, "Surface service changed"));
                }
                let now = crate::desktop::surface_windows::now_ms()?;
                let lease = self
                    .authorization_owner
                    .lease(&origin, now)
                    .map_err(|error| {
                        Error::new(
                            E_ABORT,
                            crate::ui_text::format1(
                                "app-current-authorization-unavailable",
                                "error",
                                format!("{error:?}"),
                            ),
                        )
                    })?;
                if lease.device_id() != event.binding().device() {
                    return Err(Error::new(E_ABORT, "Surface device changed"));
                }
                let config = crate::device_authorization_config::Config::from_env(&origin)
                    .map_err(|error| {
                        Error::new(
                            E_FAIL,
                            crate::ui_text::format1(
                                "app-configuration-invalid-detail",
                                "error",
                                format!("{error:?}"),
                            ),
                        )
                    })?;
                Ok((config, lease, now))
            })();
            let (config, lease, now) = match prepared {
                Ok(value) => value,
                Err(error) => {
                    failure = Some(error.to_string());
                    return BatchResumeAction::Keep(Box::new(receipt));
                }
            };
            let Some(window) = self
                .surface_windows
                .iter_mut()
                .find(|window| window.binding() == receipt.events[0].binding())
            else {
                failure = Some(crate::ui_text::text("app-surface-window-unavailable").into());
                return BatchResumeAction::Keep(Box::new(receipt));
            };
            // refresh may close windows synchronously; do not hold View's RefCell borrow during the call.
            if let Err(error) = window.batch_continuation_for(&receipt, now) {
                failure = Some(error.to_string());
                return BatchResumeAction::Keep(Box::new(receipt));
            }
            let changed = {
                let view = self.authorization.borrow();
                self.exit_requested.get()
                    || view.closed
                    || view.busy
                    || view.request.is_some()
                    || view.origin.as_deref() != Some(origin.as_str())
            };
            if changed {
                failure = Some(crate::ui_text::text("app-batch-state-changed").into());
                return BatchResumeAction::Keep(Box::new(receipt));
            }
            match window.begin_batch_continuation(receipt, now) {
                Ok(input) => BatchResumeAction::Start(config, lease, Box::new(input)),
                Err(returned) => {
                    failure = Some(returned.error.to_string());
                    BatchResumeAction::Keep(Box::new(returned.receipt))
                }
            }
        });
        self.authorization.borrow_mut().status = match result {
            Ok(true) => crate::ui_text::text("app-batch-resuming").into(),
            Ok(false) => failure.unwrap_or_else(|| crate::ui_text::text("app-batch-none").into()),
            Err(error) => {
                crate::ui_text::format1("app-batch-resume-not-started", "error", error.to_string())
            }
        };
    }
}
