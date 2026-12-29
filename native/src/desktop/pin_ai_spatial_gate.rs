//! One on-demand, read-only Loom image capability check per shared connection.
//! Only a short-lived yes/no answer reaches the UI. The worker never sees a pin.
use crate::{
    desktop::{
        device_authorization_ui::View,
        loom_execution_signal::Notify,
        popup_frozen_worker::{Job, Slot},
        State,
    },
    device_request_cancel::Cancel,
    loom_image_task::Target,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(in crate::desktop) struct Gate {
    cached: Option<(String, Instant, bool)>,
    pending: Option<Probe>,
}

struct Probe {
    id: String,
    cancel: Arc<Cancel>,
    job: Job<bool>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn connected(view: &View) -> Option<&str> {
    view.loom_id
        .as_deref()
        .filter(|id| view.connected && !view.closed && !id.is_empty())
}

pub(in crate::desktop) fn loom_id(state: &State) -> Option<String> {
    let view = state.authorization.try_borrow().ok()?;
    connected(&view).map(str::to_owned)
}

impl Gate {
    pub(in crate::desktop) fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref()?.job.deadline()
    }

    pub(in crate::desktop) fn invalidate(&mut self) {
        self.cached = None;
        if let Some(p) = &self.pending {
            p.cancel.cancel();
        }
    }

    fn status(&self, id: Option<&str>) -> Option<bool> {
        let Some(id) = id else { return Some(false) };
        self.cached
            .as_ref()
            .and_then(|(checked, at, ok)| (checked == id && at.elapsed() < TTL).then_some(*ok))
    }

    fn update(&mut self, id: Option<&str>, requested: bool, wake: impl FnOnce() -> Notify) {
        if self
            .cached
            .as_ref()
            .is_some_and(|(old, ..)| Some(old.as_str()) != id)
        {
            self.cached = None;
        }
        if let Some(p) = &mut self.pending {
            if Some(p.id.as_str()) != id {
                p.cancel.cancel();
            }
            let Some(answer) = p.job.poll() else { return };
            if !p.cancel.is_stopped() {
                self.cached = Some((p.id.clone(), Instant::now(), answer.unwrap_or(false)));
            }
            self.pending = None;
        }
        let Some(id) = id.filter(|_| requested && self.status(id).is_none()) else {
            return;
        };
        let key = id.to_owned();
        let cancel = Arc::new(Cancel::new());
        let stop = cancel.clone();
        let job = Slot::default().start("otter-spatial-ai-capabilities", Some(wake()), move |_| {
            Target::discover_for(&key, &stop).is_ok()
        });
        if let Ok(Some(job)) = job {
            self.pending = Some(Probe {
                id: id.to_owned(),
                cancel,
                job,
            });
        } else {
            self.cached = Some((id.to_owned(), Instant::now(), false));
        }
    }
}

pub(super) fn available(state: &State) -> Option<bool> {
    let Ok(view) = state.authorization.try_borrow() else {
        return Some(false);
    };
    view.ai_gate.status(connected(&view))
}

pub(in crate::desktop) fn poll(
    view: &mut View,
    requested: bool,
    wake: impl FnOnce() -> Notify,
) -> Option<bool> {
    // Borrow disjoint fields rather than cloning the connection ID on every pump tick.
    let View {
        connected: online,
        closed,
        loom_id,
        ai_gate,
        ..
    } = &mut *view;
    let id = loom_id
        .as_deref()
        .filter(|s| *online && !*closed && !s.is_empty());
    ai_gate.update(id, requested, wake);
    ai_gate.status(id)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
pub(in crate::desktop) fn fixture(state: &State, ready: bool) {
    let mut view = state.authorization.borrow_mut();
    view.connected = true;
    view.loom_id = Some("fixture-loom".into());
    view.ai_gate.cached = Some(("fixture-loom".into(), Instant::now(), ready));
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[test]
fn spatial_ai_gate_never_reuses_capabilities_after_disconnect_change_or_expiry() {
    let mut gate = Gate::default();
    let never_probe = || -> Notify { panic!("no capability request expected") };
    gate.update(None, true, never_probe);
    assert_eq!(gate.status(None), Some(false));
    let id = Some("first");
    for ready in [false, true] {
        gate.cached = Some(("first".into(), Instant::now(), ready));
        gate.update(id, true, never_probe);
        assert_eq!(gate.status(id), Some(ready));
        assert_eq!(gate.status(Some("other")), None);
        gate.update(Some("other"), false, never_probe);
        assert_eq!(gate.status(id), None);
    }
    gate.cached = Some(("first".into(), Instant::now() - TTL, true));
    assert_eq!(gate.status(id), None);
    gate.cached = Some(("first".into(), Instant::now(), true));
    gate.update(None, true, never_probe);
    assert_eq!(gate.status(id), None);
}
