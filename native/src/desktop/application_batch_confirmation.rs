//! Explicit menu selection drives native batch confirmation; recheck application state after the modal returns before consuming the prompt.
use super::*;
use crate::desktop::composition::relay::sessions::BatchConfirmationAction;
impl Application {
    pub(in crate::desktop::application) fn confirm_surface_batch(&mut self, id: &str) -> bool {
        if self.modals.blocked() || self.exit_requested.get() {
            return false;
        }
        let origin = {
            let view = self.authorization.borrow();
            if view.closed || view.busy {
                return false;
            }
            view.origin.clone()
        };
        let Some(origin) = origin else { return false };
        let Ok(now) = crate::desktop::surface_windows::now_ms() else {
            return false;
        };
        if self
            .remote_sessions
            .pending_batch_confirmation_for(&origin, now, |receipt, index| {
                receipt.events[index].id() == id
            })
            .is_none()
        {
            return false;
        }
        let flag = std::rc::Rc::new(std::cell::Cell::new(false));
        self.modals.register(&flag);
        let Some(_guard) = crate::desktop::file_dialog::Guard::begin(&flag) else {
            return true;
        };
        let mut failure = None;
        let result = self
            .remote_sessions
            .dispatch_batch_confirmation(id, |receipt, index| {
                let configured = (|| {
                    let event = &receipt.events[index];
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
                    Ok((config, lease))
                })();
                let (config, lease) = match configured {
                    Ok(value) => value,
                    Err(error) => {
                        failure = Some(error.to_string());
                        return BatchConfirmationAction::Keep(Box::new(receipt));
                    }
                };
                let Some(window) = self
                    .surface_windows
                    .iter_mut()
                    .find(|window| window.binding() == receipt.events[index].binding())
                else {
                    failure = Some(crate::ui_text::text("app-surface-window-unavailable").into());
                    return BatchConfirmationAction::Keep(Box::new(receipt));
                };
                let choice = match window.prompt_batch_choice(&receipt, index) {
                    Ok(Some(choice)) => choice,
                    Ok(None) => return BatchConfirmationAction::Keep(Box::new(receipt)),
                    Err(error) => {
                        failure = Some(error.to_string());
                        return BatchConfirmationAction::Keep(Box::new(receipt));
                    }
                };
                let now = crate::desktop::surface_windows::now_ms();
                let stopped = {
                    let view = self.authorization.borrow();
                    self.exit_requested.get()
                        || view.closed
                        || view.busy
                        || view.request.is_some()
                        || view.origin.as_deref() != Some(origin.as_str())
                };
                if stopped || now.is_err() {
                    failure = Some(crate::ui_text::text("app-surface-confirmation-changed").into());
                    return BatchConfirmationAction::Keep(Box::new(receipt));
                }
                let now = now.expect("checked clock");
                let prepared = match window.prepare_batch_decision(receipt, index, choice, now) {
                    Ok(prepared) => prepared,
                    Err(returned) => {
                        failure = Some(returned.error.to_string());
                        return BatchConfirmationAction::Keep(Box::new(returned.receipt));
                    }
                };
                match window.begin_prepared_batch_decision(prepared, now) {
                    Ok(input) => BatchConfirmationAction::Start(config, lease, Box::new(input)),
                    Err(returned) => {
                        failure = Some(returned.error.to_string());
                        let prepared = returned.prepared;
                        let mut receipt = prepared.receipt;
                        // The prompt was consumed but ownership has not transferred: preserve the explicit choice instead of restoring a prompt that can be decided again.
                        receipt
                            .observation
                            .as_mut()
                            .expect("prepared observation")
                            .as_mut()
                            .expect("prepared result")
                            .items[prepared.index]
                            .decision = Some(crate::surface_decision_runtime::Evidence {
                            decision: prepared.decision,
                            revision: receipt.revision,
                            submission: Err(crate::surface_decision_runtime::Error::NotStarted),
                        });
                        BatchConfirmationAction::Keep(Box::new(receipt))
                    }
                }
            });
        self.authorization.borrow_mut().status = match result {
            Err(error) => crate::ui_text::format1(
                "app-batch-decision-not-started",
                "error",
                error.to_string(),
            ),
            Ok(true) => crate::ui_text::text("app-batch-decision-submitting").into(),
            Ok(false) => failure.unwrap_or_else(|| {
                crate::ui_text::text("app-surface-decision-not-submitted").into()
            }),
        };
        true
    }
}
