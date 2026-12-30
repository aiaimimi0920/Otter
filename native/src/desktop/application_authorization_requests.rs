//! Cold UI request execution for the device authorization view; split from the steady-state poll loop to shrink stack lifetime and SEH unwind metadata.
use super::*;

#[cold]
#[inline(never)]
fn format_debug_error(key: &'static str, error: &dyn std::fmt::Debug) -> String {
    crate::ui_text::format1(key, "error", format!("{error:?}"))
}

impl Application {
    fn reset_remote_and_projection(
        remote_sessions: &mut crate::desktop::composition::relay::sessions::Sessions,
        view: &mut crate::desktop::device_authorization_ui::View,
        projection_receive: &mut super::super::projection::receive::Owner,
        projection_cleanup: &mut super::super::projection::cleanup::Owner,
    ) {
        super::super::projection::reset(
            remote_sessions,
            view,
            projection_receive,
            projection_cleanup,
        );
        view.recovery_candidate = None;
        view.recovery_status.clear();
        remote_sessions.cancel_discovery();
        remote_sessions.cancel_surface_requests();
        view.catalog = None;
        view.catalog_busy = false;
    }

    #[inline(never)]
    pub(super) fn consume_authorization_view_request(
        &mut self,
        request: Request,
        receive_scope: Option<super::super::projection::receive::Scope>,
        stop_preference_failed: bool,
        mut config: impl FnMut(
            &str,
        )
            -> std::result::Result<Config, crate::device_authorization_config::Error>,
    ) {
        let mut view = self.authorization.borrow_mut();
        match request {
            Request::Compute(change) => {
                self.loom_compute.request(
                    &mut view,
                    &mut self.authorization_owner,
                    *change,
                    self.execution_wake.callback(),
                );
            }
            Request::AccountProjection(_)
            | Request::WatchLive(_)
            | Request::StopLive(_)
            | Request::SendProjection(_)
            | Request::SendSnapshot(_)
            | Request::ShareProjection(_)
            | Request::SendProjectionGroup(_)
            | Request::StopProjectionGroup(_)
            | Request::CancelProjectionSend
            | Request::StopProjectionSend(_)
            | Request::RetryProjectionSend(_)
            | Request::SubmitProjectionEdit(_)
            | Request::ResolveProjectionEdit(_, _)
            | Request::SetProjectionEditMode(_, _)
            | Request::InitializeProjectionEdit(_)
            | Request::CancelProjectionEdit
            | Request::ConfirmSurface(_)
            | Request::ResumeSurface(_)
            | Request::ReceivePolicy(_)
            | Request::ReceivePause(_)
            | Request::OpenArt { .. } => {
                unreachable!("pre-view requests consumed before borrowing view")
            }
            Request::ProjectionTargets => {
                if self.modals.blocked()
                    || self.exit_requested.get()
                    || self.projection_receive.busy()
                    || self.projection_edit.busy()
                {
                    view.targets.status =
                        crate::ui_text::text("app-target-catalog-app-busy").into();
                } else {
                    super::super::projection::targets::start(
                        &mut view,
                        &mut self.authorization_owner,
                        &mut self.remote_sessions,
                        &mut config,
                    );
                }
            }
            Request::Projection(request) => {
                if self.modals.blocked()
                    || self.exit_requested.get()
                    || self.restore_job.is_some()
                    || self.projection_receive.busy()
                    || self.projection_edit.busy()
                {
                    view.projection.status =
                        crate::ui_text::text("app-projection-workspace-switching").into();
                } else if matches!(
                    request,
                    crate::desktop::device_authorization_ui::projection::Request::Accept(_)
                        | crate::desktop::device_authorization_ui::projection::Request::Import(_)
                        | crate::desktop::device_authorization_ui::projection::Request::Reattach(_)
                ) && receive_scope.is_none()
                {
                    view.projection.status =
                        crate::ui_text::text("app-projection-workspace-unsafe").into();
                } else if super::super::projection::start(
                    &mut view,
                    request,
                    &mut self.authorization_owner,
                    &mut self.remote_sessions,
                    &self.projection_profile,
                    &mut config,
                ) {
                    self.projection_receive.waiting(receive_scope);
                }
            }
            Request::RestoreSurface(candidate) => {
                let result = super::super::surface_remount::start(
                    &mut view,
                    candidate,
                    &mut self.authorization_owner,
                    &mut self.remote_sessions,
                    &self.surface_windows,
                    self.live_sessions.len(),
                    &mut config,
                );
                view.mount_busy = self.remote_sessions.attaching();
                view.restoring = result.is_ok();
                view.recovery_status = match result {
                    Ok(()) => crate::ui_text::text("app-recovery-remounting").into(),
                    Err(error) => error,
                };
            }
            Request::LoadRecovery(path) => {
                view.recovery.clear();
                view.recovery_candidate = None;
                let result = self.remote_sessions.read_recovery_file(path);
                view.recovery_busy = result.is_ok();
                view.recovery_status = match result {
                    Ok(()) => crate::ui_text::text("app-recovery-reading").into(),
                    Err(error) => crate::ui_text::format1(
                        "app-recovery-file-not-read",
                        "error",
                        error.to_string(),
                    ),
                };
            }
            Request::QueryRecovery(record) => {
                view.recovery_candidate = None;
                let result = super::super::surface_recovery::query(
                    &record,
                    view.origin.as_deref(),
                    &mut self.authorization_owner,
                    &mut self.remote_sessions,
                    &mut config,
                );
                view.recovery_busy = result.is_ok();
                view.recovery_status = match result {
                    Ok(()) => crate::ui_text::text("app-recovery-querying").into(),
                    Err(error) => error,
                };
            }
            Request::Select(origin) => {
                view.connected = false;
                view.loom_id = None;
                if view.origin.as_ref() != Some(&origin) {
                    Self::reset_remote_and_projection(
                        &mut self.remote_sessions,
                        &mut view,
                        &mut self.projection_receive,
                        &mut self.projection_cleanup,
                    );
                    if let Some(old) = &view.origin {
                        let _ = self.authorization_owner.invalidate(old);
                    }
                    view.origin = Some(origin);
                    view.busy = false;
                    view.status = crate::ui_text::text("app-service-selected-no-session").into();
                }
            }
            Request::Cancel => {
                view.connected = false;
                view.loom_id = None;
                Self::reset_remote_and_projection(
                    &mut self.remote_sessions,
                    &mut view,
                    &mut self.projection_receive,
                    &mut self.projection_cleanup,
                );
                if let Some(origin) = &view.origin {
                    let _ = self.authorization_owner.invalidate(origin);
                }
                view.busy = false;
                if !stop_preference_failed {
                    view.status = crate::ui_text::text("app-session-cleared").into();
                }
                // Old sessions without local Art trust do not touch the profile; configuration capture performs no I/O, and revocation commits through the existing bounded background owner.
                if let Some(origin) = view
                    .origin
                    .as_deref()
                    .filter(|o| self.art_issuers.is_trusted(o))
                {
                    let result = config(origin)
                        .map_err(|_| {
                            crate::ui_text::text("app-offline-clear-invalid-config").to_owned()
                        })
                        .and_then(|config| {
                            self.authorization_owner
                                .start(Task::ClearOffline { config })
                                .map_err(|e| {
                                    format_debug_error("app-offline-clear-not-started", &e)
                                })
                        });
                    match result {
                        Ok(()) => {
                            view.busy = true;
                            view.status = crate::ui_text::text("app-offline-clear-started").into();
                        }
                        Err(error) => view.status = error,
                    }
                }
            }
            Request::Discover => {
                view.catalog = None;
                let result = view
                    .origin
                    .as_deref()
                    .ok_or_else(|| crate::ui_text::text("app-service-not-selected").to_owned())
                    .and_then(|origin| {
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_err(|_| {
                                crate::ui_text::text("app-system-time-invalid").to_owned()
                            })?;
                        let now = u64::try_from(now.as_millis()).map_err(|_| {
                            crate::ui_text::text("app-system-time-out-of-range").to_owned()
                        })?;
                        let lease = self.authorization_owner.lease(origin, now).map_err(|e| {
                            format_debug_error("app-authorization-required-detail", &e)
                        })?;
                        let config = config(origin).map_err(|e| {
                            format_debug_error("app-configuration-invalid-detail", &e)
                        })?;
                        self.remote_sessions.discover(config, lease).map_err(|e| {
                            crate::ui_text::format1(
                                "app-catalog-task-not-started",
                                "error",
                                e.to_string(),
                            )
                        })
                    });
                view.catalog_busy = result.is_ok();
                view.status = match result {
                    Ok(()) => crate::ui_text::text("app-remote-catalog-querying").into(),
                    Err(error) => error,
                };
            }
            Request::Start(action) => {
                // Generic authorization has no managed Loom identity for local compute consent.
                view.loom_id = None;
                Self::reset_remote_and_projection(
                    &mut self.remote_sessions,
                    &mut view,
                    &mut self.projection_receive,
                    &mut self.projection_cleanup,
                );
                if let Some(origin) = &view.origin {
                    let result = Config::from_env(origin)
                        .map_err(|e| format_debug_error("app-configuration-invalid-detail", &e))
                        .and_then(|config| {
                            self.authorization_owner
                                .start(Task::Configured { config, action })
                                .map_err(|e| format_debug_error("app-task-not-started", &e))
                        });
                    match result {
                        Ok(()) => {
                            view.busy = true;
                            view.status = match action {
                                Action::RequestPairing => {
                                    crate::ui_text::text("app-pairing-submitting")
                                }
                                Action::AwaitApproval => {
                                    crate::ui_text::text("app-pairing-awaiting-approval")
                                }
                                Action::Renew => {
                                    crate::ui_text::text("app-authorization-requesting")
                                }
                            }
                            .into();
                        }
                        Err(error) => {
                            view.busy = false;
                            view.status = error;
                        }
                    }
                }
            }
        }
        events::refresh(&mut self.authorization_owner, &mut view);
    }
}
