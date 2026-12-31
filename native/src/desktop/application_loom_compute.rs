//! Start only from a verified managed session and a matching on-disk approval. Never retain a device token in UI state.
use crate::{
    desktop::{
        application::Application,
        device_authorization_ui::{self as ui, compute},
        loom_execution_signal::Notify,
    },
    device_authorization_config::Config,
    device_authorization_lease::Lease,
    device_authorization_owner::Owner as Sessions,
    loom_compute::{
        consent::{Choice, Grant, Scope},
        Worker,
    },
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
#[path = "application_loom_compute_job.rs"]
mod job;
use job::Job;

#[derive(Default)]
pub(in crate::desktop::application) struct Owner {
    online: bool,
    reload: bool,
    renewed: bool,
    stopping: bool,
    denied: Option<Arc<Scope>>,
    job: Option<Job>,
    launch: Option<(PathBuf, Grant)>,
    worker: Option<Worker>,
}

fn signed(sessions: &mut Sessions, scope: &Scope) -> Option<Lease> {
    let now = crate::desktop::surface_windows::now_ms().ok()?;
    let lease = sessions.lease(&scope.origin, now).ok()?;
    (lease.device_id() == scope.device_id && lease.validate(&scope.origin, now).is_ok())
        .then_some(lease)
}

impl Owner {
    pub(super) fn connected(&mut self, view: &mut compute::View, scope: Scope) {
        if self.online && view.scope.as_deref() == Some(&scope) {
            // Adopt the new lease between polls without restarting the executor.
            if self.worker.is_some() && !self.stopping {
                self.renewed = true;
            } else if view.projects.is_some()
                && view.issue.is_none()
                && self.launch.is_none()
                && !view.busy
            {
                self.reload = true;
            }
            return;
        }
        self.pause();
        self.online = true;
        self.reload = self.denied.as_deref() != Some(&scope);
        *view = compute::View {
            scope: Some(Arc::new(scope)),
            busy: self.reload,
            issue: (!self.reload).then_some("integration-compute-revoke-failed"),
            ..Default::default()
        };
    }

    fn stop(&mut self) {
        self.reload = false;
        self.renewed = false;
        self.launch = None;
        if let Some(worker) = &self.worker {
            worker.stop();
            self.stopping = true;
        }
    }

    fn pause(&mut self) {
        self.online = false;
        self.stop();
        if let Some(job) = &self.job {
            job.cancel();
        }
    }

    pub(super) fn disconnect(&mut self, view: &mut compute::View) {
        self.pause();
        view.busy = self.job.is_some();
        view.status = None;
    }

    pub(in crate::desktop::application) fn deadline(&self) -> Option<Instant> {
        self.job.as_ref().and_then(Job::deadline).or_else(|| {
            self.worker.as_ref().map(|_| {
                Instant::now() + Duration::from_millis(if self.stopping { 25 } else { 1000 })
            })
        })
    }

    pub(in crate::desktop::application) fn request(
        &mut self,
        view: &mut ui::View,
        sessions: &mut Sessions,
        change: compute::Change,
        notify: Notify,
    ) {
        let revoke = change.choice.revokes();
        if view.closed
            || view.compute.busy
            || self.job.is_some()
            || !view
                .compute
                .scope
                .as_ref()
                .is_some_and(|s| Arc::ptr_eq(s, &change.scope))
            || (!revoke
                && (!self.online
                    || !compute::online(view)
                    || signed(sessions, &change.scope).is_none()))
        {
            return;
        }
        self.stop();
        if revoke {
            self.denied = Some(change.scope.clone());
        }
        self.start_job(&mut view.compute, change.scope, Some(change.choice), notify);
    }

    fn start_job(
        &mut self,
        view: &mut compute::View,
        scope: Arc<Scope>,
        choice: Option<Choice>,
        notify: Notify,
    ) {
        let revoke = choice.as_ref().is_some_and(Choice::revokes);
        view.status = None;
        view.issue = None;
        self.job = super::profile().and_then(|root| Job::start(root, scope, choice, notify).ok());
        view.busy = self.job.is_some();
        if !view.busy {
            view.issue = Some(if revoke {
                "integration-compute-revoke-failed"
            } else {
                "integration-compute-unavailable"
            });
        }
    }

    fn settle(&mut self, view: &mut compute::View) {
        let Some(job) = self.job.as_mut() else { return };
        let Some(result) = job.poll() else { return };
        let current = view
            .scope
            .as_ref()
            .is_some_and(|s| Arc::ptr_eq(s, &job.scope));
        if result.is_ok() && !job.loading && self.denied.as_deref() == Some(job.scope.as_ref()) {
            self.denied = None;
            if !current && self.online && view.scope.as_deref() == Some(job.scope.as_ref()) {
                self.reload = true;
            }
        }
        if current {
            view.busy = false;
            match result {
                Ok(grant) => {
                    view.projects = grant.as_ref().map(|g| g.projects_root.clone());
                    view.herdr = grant.as_ref().and_then(|g| g.herdr_config.clone());
                    if self.online {
                        self.launch = grant.map(|g| (job.profile.clone(), g));
                    }
                }
                Err(_) if job.revoke => view.issue = Some("integration-compute-revoke-failed"),
                Err(_) if self.online => {
                    view.issue = Some(if job.loading {
                        "integration-compute-review"
                    } else {
                        "integration-compute-save-failed"
                    })
                }
                Err(_) => {}
            }
        }
        self.job = None;
    }

    fn reap(&mut self, view: &mut compute::View) {
        let Some(worker) = &self.worker else { return };
        if !self.stopping {
            view.status = Some(worker.status());
        }
        if worker.finished() {
            self.reload |= self.renewed && self.online;
            self.renewed = false;
            self.stopping = false;
            self.worker = None;
        }
    }
}

impl Application {
    pub(in crate::desktop::application) fn shutdown_loom_compute(&mut self) {
        let mut view = self.authorization.borrow_mut();
        let owner = &mut self.loom_compute;
        // Exit can preempt the next pump after a menu command. Only honor a queued reduction of authority.
        if matches!(&view.request, Some(ui::Request::Compute(change)) if change.choice.revokes()) {
            if let Some(ui::Request::Compute(change)) = view.request.take() {
                owner.request(
                    &mut view,
                    &mut self.authorization_owner,
                    *change,
                    self.execution_wake.callback(),
                );
            }
        }
        owner.disconnect(&mut view.compute);
        owner.worker.take();
        if let Some(mut job) = owner.job.take() {
            if job.revoke && matches!(job.finish(), Some(Ok(_))) {
                owner.denied = None;
            }
        }
        if owner.denied.is_some() {
            self.error.get_or_insert_with(|| {
                windows::core::Error::new(
                    windows::Win32::Foundation::E_FAIL,
                    crate::ui_text::text("integration-compute-revoke-failed"),
                )
            });
        }
    }

    pub(in crate::desktop::application) fn process_loom_compute(&mut self) {
        let owner = &mut self.loom_compute;
        let mut auth = self.authorization.borrow_mut();
        if owner.online
            && (!compute::online(&auth) || !self.local_loom.enabled() || self.exit_requested.get())
        {
            owner.disconnect(&mut auth.compute);
        }
        let view = &mut auth.compute;
        owner.reap(view);
        owner.settle(view);
        if owner.renewed && !owner.stopping {
            if let (Some(worker), Some(scope)) = (&owner.worker, &view.scope) {
                if let Some(lease) = signed(&mut self.authorization_owner, scope) {
                    owner.renewed = !worker.renew(lease);
                }
            }
        }
        if !owner.online || owner.job.is_some() || owner.worker.is_some() {
            return;
        }
        let Some(scope) = &view.scope else { return };
        if owner.reload {
            owner.reload = false;
            let scope = scope.clone();
            owner.start_job(view, scope, None, self.execution_wake.callback());
            return;
        }
        let Some((profile, grant)) = owner.launch.take() else {
            return;
        };
        owner.worker = signed(&mut self.authorization_owner, scope).and_then(|lease| {
            let config = Config::from_env(&scope.origin).ok()?;
            if config.identity_root() != profile {
                return None;
            }
            Worker::start(config, lease, scope.loom_id.clone(), grant, profile).ok()
        });
        if owner.worker.is_none() {
            view.issue = Some("integration-compute-unavailable");
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "application_loom_compute_tests.rs"]
mod loom_compute;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
#[path = "application_loom_compute_joint.rs"]
mod joint;
