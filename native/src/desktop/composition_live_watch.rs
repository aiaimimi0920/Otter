//! Opt-in, session-local visual alerts. The Live HWND owns selection/timer
//! state; the session owns the cancellable reader through asynchronous close.
use super::*;
use crate::{live_frames::Observer, native_menu::Item};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
#[path = "composition_live_watch_worker.rs"]
mod worker;
pub(in crate::desktop::composition::live) use worker::Runner;

const TIMER: usize = 0x5745;
const OFF: usize = 0x1e20;
const CHANGE: usize = 0x1e30;
const RED: usize = 0x1e40;
const GREEN: usize = 0x1e50;
const CENTRE: usize = 0x1e60;
const PULSE: Duration = Duration::from_secs(4);
const INTERVAL: Duration = Duration::from_millis(750);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Trigger {
    Change,
    Red,
    Green,
}

#[derive(Default)]
pub(super) struct Control {
    source: RefCell<Option<Observer<Texture>>>,
    trigger: Cell<Option<Trigger>>,
    centre: Cell<bool>,
    held: Cell<bool>,
    failed: Cell<bool>,
    due: Cell<bool>,
    last: Cell<Option<(u64, Instant)>>,
    pulse: Cell<Option<Instant>>,
    cancel: RefCell<Option<Arc<AtomicBool>>>,
}

impl LiveWindow {
    // Installed only for capture-owned local sessions, never on a remote viewer.
    pub(in crate::desktop::composition::live) fn watch_source(&self, source: Observer<Texture>) {
        self.state.watch.source.replace(Some(source));
    }
    pub(in crate::desktop::composition::live) fn watch_held(&self, held: bool) {
        let control = &self.state.watch;
        if control.held.replace(held) != held {
            control.reset(self.hwnd);
            // Do not seed a new baseline from the old retained frame on restore.
            if !held {
                control.remember_latest();
            }
        }
    }
}

impl Control {
    fn remember_latest(&self) {
        let latest = self.source.borrow().as_ref().and_then(Observer::latest);
        self.last
            .set(latest.map(|frame| (frame.sequence, Instant::now())));
    }
    fn reset(&self, hwnd: HWND) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        self.last.set(None);
        self.due.set(true);
        if self.pulse.take().is_some() && !hwnd.0.is_null() {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
    pub(super) fn stop(&self, hwnd: HWND) {
        self.reset(hwnd);
        if self.trigger.take().is_some() && !hwnd.0.is_null() {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER);
            }
        }
    }
    fn fail(&self, hwnd: HWND) {
        self.stop(hwnd);
        self.failed.set(true);
    }
    fn status(&self, delivery: Option<Instant>) -> &'static str {
        if self.failed.get() {
            "live-watch-failed"
        } else if self.held.get() {
            "live-watch-held"
        } else if let Some(when) = delivery {
            if when.elapsed() >= Duration::from_secs(2) {
                "live-watch-retained"
            } else {
                "live-watch-updating"
            }
        } else {
            "live-watch-waiting"
        }
    }
    pub(super) fn notice(&self) -> Option<&'static str> {
        self.pulse.get()?;
        Some(match self.trigger.get()? {
            Trigger::Change => "live-watch-changed",
            Trigger::Red => "live-watch-red-seen",
            Trigger::Green => "live-watch-green-seen",
        })
    }
}

fn local(state: &State) -> bool {
    !state.closed.get()
        && !state.popup.get()
        && !state.input.borrow().remote
        && state.watch.source.borrow().is_some()
}

pub(super) fn append(
    state: &State,
    items: &mut Vec<Item>,
    entry: impl Fn(usize, &str, bool, bool) -> Item,
) {
    if !local(state) {
        return;
    }
    let c = &state.watch;
    let tr = crate::ui_text::text;
    let mode = c.trigger.get();
    let active = mode.is_some();
    let unlocked = !state.group_locked.get() && !state.group_hidden.get();
    let mut parent = entry(
        0,
        tr(if c.failed.get() {
            "live-watch-failed"
        } else {
            "live-watch-title"
        }),
        unlocked || active,
        active,
    );
    let delivery = state.host.borrow().as_ref().and_then(Host::last_delivery);
    let mut choices = vec![entry(0, tr(c.status(delivery)), false, false)];
    for (id, label, test) in [
        (OFF, "live-watch-off", None),
        (CHANGE, "live-watch-change", Some(Trigger::Change)),
        (RED, "live-watch-red", Some(Trigger::Red)),
        (GREEN, "live-watch-green", Some(Trigger::Green)),
    ] {
        let mut item = entry(id, tr(label), unlocked || id == OFF, mode == test);
        item.radio = true;
        choices.push(item);
    }
    choices.push(entry(
        CENTRE,
        tr("live-watch-centre"),
        unlocked,
        c.centre.get(),
    ));
    parent.children = Some(choices);
    items.push(parent);
}

pub(super) unsafe fn handle(hwnd: HWND, state: &State, message: u32, wp: WPARAM) -> bool {
    let c = &state.watch;
    if message == WM_TIMER && wp.0 == TIMER {
        if c.trigger.get().is_some() {
            c.due.set(true);
            if c.pulse.get().is_some_and(|t| t.elapsed() >= PULSE) {
                c.pulse.set(None);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        return true;
    }
    if message != WM_SYSCOMMAND || !matches!(wp.0, OFF | CHANGE | RED | GREEN | CENTRE) {
        return false;
    }
    if !local(state) || state.menu_open.get() {
        return true;
    }
    if wp.0 == OFF {
        c.stop(hwnd);
        c.failed.set(false);
    } else if !state.group_locked.get() && !state.group_hidden.get() {
        c.reset(hwnd);
        if wp.0 == CENTRE {
            c.centre.set(!c.centre.get());
        } else if SetTimer(Some(hwnd), TIMER, INTERVAL.as_millis() as u32, None) == 0 {
            c.fail(hwnd);
        } else {
            c.trigger.set(Some(match wp.0 {
                RED => Trigger::Red,
                GREEN => Trigger::Green,
                _ => Trigger::Change,
            }));
            c.failed.set(false);
        }
    }
    true
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
#[path = "composition_live_watch_tests.rs"]
mod tests;
