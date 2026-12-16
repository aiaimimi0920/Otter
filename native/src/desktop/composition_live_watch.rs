//! Opt-in, session-local visual alerts. The Live HWND owns selection/timer
//! state; the session owns the cancellable reader through asynchronous close.
use super::super::chrome::{WatchFeed, WatchRule as Trigger};
use super::*;
use crate::{live_frames::Observer, native_menu::Item};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
#[path = "composition_live_watch_halo.rs"]
mod halo;
#[path = "composition_live_watch_worker.rs"]
mod worker;
pub(in crate::desktop::composition::live) use worker::Runner;

const TIMER: usize = 0x5745;
// Independent repaint clock: never schedules a readback or shifts the sampling timer.
const PULSE_TIMER: usize = 0x5746;
const OFF: usize = 0x1e20;
const CHANGE: usize = 0x1e30;
const RED: usize = 0x1e40;
const GREEN: usize = 0x1e50;
const CENTRE: usize = 0x1e60;
const PULSE: Duration = Duration::from_secs(4);
const INTERVAL: Duration = Duration::from_millis(750);

fn redraw(hwnd: HWND) {
    if !hwnd.0.is_null() {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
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
    halo: Cell<Option<halo::Halo>>,
    halo_busy: Cell<bool>,
    halo_failed: Cell<bool>,
    cancel: RefCell<Option<Arc<AtomicBool>>>,
}

impl State {
    pub(super) fn sync_watch_geometry(&self, hwnd: HWND, message: u32) {
        if matches!(message, WM_WINDOWPOSCHANGED | WM_SIZE) && self.watch.pulse.get().is_some() {
            self.sync_watch_halo(hwnd);
        }
    }

    pub(super) fn sync_watch_halo(&self, hwnd: HWND) {
        let c = &self.watch;
        if c.pulse.get().is_none() || c.halo_failed.get() || c.halo_busy.replace(true) {
            return;
        }
        // Win32 can reenter stop/hide while creating, positioning or destroying the popup.
        let mut layer = c.halo.take();
        if let Some(alert) = self.visible_alert(hwnd) {
            match unsafe { halo::Halo::update(&mut layer, hwnd, self, alert) } {
                Ok(()) if self.visible_alert(hwnd).is_some() => c.halo.set(layer.take()),
                Err(error) => {
                    // Fail closed on affinity/allocation failure; don't retry at 30 FPS.
                    c.halo_failed.set(true);
                    eprintln!("native-live-alert: halo unavailable: {error}");
                }
                _ => {}
            }
        }
        drop(layer);
        c.halo_busy.set(false);
    }

    fn visible_alert(&self, hwnd: HWND) -> Option<(Trigger, u16)> {
        let alert = self.watch.alert(Instant::now())?;
        unsafe {
            (!self.closed.get()
                && !self.group_hidden.get()
                && !hwnd.0.is_null()
                && IsWindow(Some(hwnd)).as_bool()
                && IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool())
            .then_some(alert)
        }
    }
}

impl LiveWindow {
    fn start_pulse(&self, now: Instant) {
        let c = &self.state.watch;
        if self.hwnd.0.is_null() || unsafe { SetTimer(Some(self.hwnd), PULSE_TIMER, 33, None) } == 0
        {
            c.fail(self.hwnd);
            return;
        }
        c.halo_failed.set(false);
        c.pulse.set(Some(now));
        self.state.sync_watch_halo(self.hwnd);
        redraw(self.hwnd);
    }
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
            redraw(self.hwnd);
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
        self.clear_pulse(hwnd);
    }
    fn clear_pulse(&self, hwnd: HWND) {
        if self.pulse.take().is_some() && !hwnd.0.is_null() {
            unsafe {
                let _ = KillTimer(Some(hwnd), PULSE_TIMER);
            }
            redraw(hwnd);
        }
        drop(self.halo.take());
    }
    fn tick(&self, hwnd: HWND, timer: usize, now: Instant) {
        if timer == PULSE_TIMER {
            if let Some(start) = self.pulse.get() {
                if now.duration_since(start) >= PULSE {
                    self.clear_pulse(hwnd);
                } else {
                    redraw(hwnd);
                }
            }
        } else if self.trigger.get().is_some() && self.sample_due(now) {
            self.due.set(true);
        }
    }
    fn sample_due(&self, now: Instant) -> bool {
        self.last
            .get()
            .is_none_or(|(_, t)| now.duration_since(t) >= INTERVAL)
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
        redraw(hwnd);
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
    pub(super) fn armed(&self) -> Option<(Option<Trigger>, WatchFeed, bool)> {
        let centre = self.centre.get();
        if self.failed.get() {
            return Some((None, WatchFeed::Failed, centre));
        }
        let feed = if self.held.get() {
            WatchFeed::Held
        } else {
            WatchFeed::Active
        };
        Some((Some(self.trigger.get()?), feed, centre))
    }
    pub(super) fn alert(&self, now: Instant) -> Option<(Trigger, u16)> {
        let elapsed = now.duration_since(self.pulse.get()?);
        if elapsed >= PULSE {
            return None;
        }
        let remaining = PULSE.as_millis() - elapsed.as_millis();
        Some((
            self.trigger.get()?,
            (remaining * 1000 / PULSE.as_millis()).max(1) as u16,
        ))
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
    if message == WM_TIMER && matches!(wp.0, TIMER | PULSE_TIMER) {
        c.tick(hwnd, wp.0, Instant::now());
        if wp.0 == PULSE_TIMER {
            state.sync_watch_halo(hwnd);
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
        redraw(hwnd);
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
        redraw(hwnd);
    }
    true
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-live")))]
#[path = "composition_live_watch_tests.rs"]
mod tests;
