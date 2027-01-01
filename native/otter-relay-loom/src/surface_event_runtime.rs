//! Bounded background click transaction; return the unique owner/event and retain execution evidence separately from delivery-time authorization.
use crate::{
    device_authorization_config::{Config, Error as PrepareError},
    device_authorization_lease::{Error as LeaseError, Lease},
    device_session_client::Client,
    live_relay_control_runtime::Slot,
    live_relay_http::{ConfirmationError, ConvergenceError, SubmitError},
    surface_action_ack::Ack,
    surface_click_event::ClickEvent,
    surface_control_connection::Connection,
    surface_convergence::Snapshot,
    surface_lifecycle_owner::Owner,
};
use otter_core::unwind::{spawn_typed, JoinHandle};
use std::{
    io,
    os::windows::io::BorrowedHandle,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Stopped,
    Panicked,
    Preparation(PrepareError),
    Submit(SubmitError),
    Convergence(ConvergenceError),
    Confirmation(ConfirmationError),
    Decision(crate::surface_decision_runtime::Error),
}
pub struct Outcome {
    pub owner: Owner,
    pub event: ClickEvent,
    pub result: Result<Ack, Error>,
    /// None means no valid submission ACK was received; later failures do not overwrite an already received ACK.
    pub convergence: Option<Result<Snapshot, Error>>,
    /// Read once only after awaiting confirmation; success does not establish current permission to display or submit approval.
    pub confirmation: Option<Result<crate::surface_confirmation::Request, Error>>,
    pub decision: Option<crate::surface_decision_runtime::Evidence>,
    /// ACKs are execution evidence, not current authorization. Retain result after revocation, but do not apply updates to the UI.
    pub delivery: Result<(), LeaseError>,
}
pub struct StartError {
    pub owner: Box<Owner>,
    pub event: Box<ClickEvent>,
    pub error: io::Error,
}
struct Completed {
    owner: Owner,
    event: ClickEvent,
    result: Result<Ack, Error>,
    convergence: Option<Result<Snapshot, Error>>,
    confirmation: Option<Result<crate::surface_confirmation::Request, Error>>,
}
#[inline(never)]
fn run_event(
    connection: Connection,
    task: &Lease,
    owner: &Owner,
    revision: u64,
    event: &mut ClickEvent,
    convergence: &mut Option<Result<Snapshot, Error>>,
    confirmation: &mut Option<Result<crate::surface_confirmation::Request, Error>>,
) -> Result<Ack, Error> {
    let client = connection
        .into_client(task)
        .map_err(|e| e.map_or(Error::Stopped, Error::Preparation))?;
    let control = task.control(&client).map_err(|_| Error::Stopped)?;
    let ack = control
        .submit_surface_click(owner, revision, event)
        .map_err(Error::Submit)?;
    // Catch convergence-stage exceptions independently to avoid losing received submission evidence.
    let observed = otter_core::unwind::catch_once(|| {
        control.converge_surface(event, &ack, Instant::now() + Duration::from_secs(25))
    });
    match observed {
        Ok(outcome) => {
            let mut ack = outcome.ack;
            if matches!(outcome.result, Err(ConvergenceError::ConfirmationRequired)) {
                // Later read exceptions cannot erase confirmed waiting state or replay the original action.
                let prompt =
                    otter_core::unwind::catch_once(|| control.surface_confirmation(event, &ack));
                match prompt {
                    Ok(prompt) => {
                        *confirmation = Some(prompt.result.map_err(Error::Confirmation));
                        ack = prompt.ack;
                    }
                    Err(_) => *confirmation = Some(Err(Error::Panicked)),
                }
            }
            *convergence = Some(outcome.result.map_err(Error::Convergence));
            Ok(ack)
        }
        Err(_) => {
            *convergence = Some(Err(Error::Panicked));
            Ok(ack)
        }
    }
}
pub struct Job {
    lease: Arc<Lease>,
    thread: Option<JoinHandle<Completed>>,
    slot: Option<Slot>,
}
impl Job {
    pub fn start(
        config: Config,
        lease: Lease,
        owner: Owner,
        revision: u64,
        event: ClickEvent,
    ) -> Result<Self, StartError> {
        Self::spawn(
            Connection::Configured(config),
            lease,
            owner,
            revision,
            event,
        )
    }
    pub fn start_prepared(
        client: Client,
        lease: Lease,
        owner: Owner,
        revision: u64,
        event: ClickEvent,
    ) -> Result<Self, StartError> {
        Self::spawn(Connection::Prepared(client), lease, owner, revision, event)
    }
    fn spawn(
        connection: Connection,
        lease: Lease,
        owner: Owner,
        revision: u64,
        event: ClickEvent,
    ) -> Result<Self, StartError> {
        let slot = match Slot::acquire() {
            Ok(slot) => slot,
            Err(error) => {
                return Err(StartError {
                    owner: Box::new(owner),
                    event: Box::new(event),
                    error,
                })
            }
        };
        // Return all input even if spawn fails; once started, the worker exclusively owns the owner and event and never duplicates submission.
        let transfer = Arc::new(Mutex::new(Some((owner, event))));
        let worker = transfer.clone();
        let lease = Arc::new(lease);
        let task = lease.clone();
        let thread = spawn_typed("otter-surface-event", move || {
            let (owner, mut event) = worker
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take()
                .expect("single event transfer");
            let mut convergence = None;
            let mut confirmation = None;
            let result = otter_core::unwind::catch_once(|| {
                run_event(
                    connection,
                    &task,
                    &owner,
                    revision,
                    &mut event,
                    &mut convergence,
                    &mut confirmation,
                )
            })
            .unwrap_or(Err(Error::Panicked));
            Completed {
                owner,
                event,
                result,
                convergence,
                confirmation,
            }
        });
        match thread {
            Ok(thread) => Ok(Self {
                lease,
                thread: Some(thread),
                slot: Some(slot),
            }),
            Err(error) => {
                let (owner, event) = transfer
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .take()
                    .expect("unstarted event");
                Err(StartError {
                    owner: Box::new(owner),
                    event: Box::new(event),
                    error,
                })
            }
        }
    }
    pub fn request_stop(&self) {
        self.lease.revoke();
    }
    pub fn wait_handle(&self) -> Option<BorrowedHandle<'_>> {
        self.thread.as_ref().map(|thread| thread.as_handle())
    }
    /// The caller supplies the current time; finished threads occupy shared capacity until explicitly reaped.
    pub fn try_join(&mut self, now_ms: u64) -> Option<Outcome> {
        if !self.thread.as_ref()?.is_finished() {
            return None;
        }
        let completed = self
            .thread
            .take()?
            .join()
            .expect("worker contains submission panic");
        self.slot.take();
        let delivery = self
            .lease
            .validate(completed.owner.binding().origin(), now_ms);
        Some(Outcome {
            owner: completed.owner,
            event: completed.event,
            result: completed.result,
            convergence: completed.convergence,
            confirmation: completed.confirmation,
            decision: None,
            delivery,
        })
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.request_stop();
        // The normal application path must first wait/try_join to save evidence; fallback ensures no threads remain.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
