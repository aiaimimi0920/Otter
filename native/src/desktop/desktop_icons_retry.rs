//! A restore owns the icon list only until the UI takes it for a new guard,
//! a manual toggle or shutdown. Never consult the worker thread's TLS state.
use super::*;
use std::sync::{Condvar, Mutex};

const DELAYS: [u64; 4] = [200, 500, 1200, 2500];
static PENDING: Pending = Pending::new();

struct Pending {
    state: Mutex<(u64, Option<HideMethod>)>,
    changed: Condvar,
}

impl Pending {
    const fn new() -> Self {
        Self {
            state: Mutex::new((0, None)),
            changed: Condvar::new(),
        }
    }

    fn replace(&self, method: Option<HideMethod>) -> (u64, Option<HideMethod>) {
        let mut state = self.state.lock().unwrap();
        state.0 = state.0.wrapping_add(1);
        let prior = std::mem::replace(&mut state.1, method);
        self.changed.notify_all();
        (state.0, prior)
    }

    fn wait(&self, generation: u64, ms: u64) -> bool {
        let (state, _) = self
            .changed
            .wait_timeout_while(
                self.state.lock().unwrap(),
                Duration::from_millis(ms),
                |state| state.0 == generation,
            )
            .unwrap();
        state.0 == generation
    }

    // Ownership must not move between validating the generation and dispatching
    // the command or clearing its recovery marker. Never hold it during backoff.
    fn done(&self, generation: u64, restore: impl FnOnce(HideMethod) -> bool) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.0 != generation || state.1.is_none() {
            return true;
        }
        if restore(state.1.unwrap()) {
            state.1 = None;
            return true;
        }
        false
    }

    fn retry(
        &self,
        generation: u64,
        mut wait: impl FnMut(u64) -> bool,
        mut restore: impl FnMut(HideMethod) -> bool,
    ) {
        for delay in DELAYS {
            if !wait(delay) || self.done(generation, &mut restore) {
                break;
            }
        }
        // On exhaustion retain ownership and the durable marker for shutdown/restart.
    }
}

pub(super) fn take_pending() -> Option<HideMethod> {
    PENDING.replace(None).1
}

pub(super) fn schedule_async_restore(profile: Option<PathBuf>, method: HideMethod) {
    let generation = PENDING.replace(Some(method)).0;
    let fallback = profile.clone();
    let spawned = std::thread::Builder::new()
        .name("otter-desktop-icons-restore".into())
        .spawn(move || {
            let restore = |method| unsafe { restore_icons(profile.as_deref(), method) };
            if method == HideMethod::ExplorerCommand {
                let (pt, _) = unsafe { sample_pointer() };
                let mut gate = RestoreGate::new(Instant::now(), pt);
                loop {
                    if !PENDING.wait(generation, ASYNC_RESTORE_POLL_MS) {
                        return;
                    }
                    let (pt, down) = unsafe { sample_pointer() };
                    if gate.ready(Instant::now(), pt, down) {
                        break;
                    }
                }
                if PENDING.done(generation, restore) {
                    return;
                }
            }
            PENDING.retry(generation, |ms| PENDING.wait(generation, ms), restore);
        });
    if spawned.is_err() {
        PENDING.done(generation, |method| unsafe {
            restore_icons(fallback.as_deref(), method)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_restore_clears_owned_marker_without_manual_override() {
        for delay in [120, 300, 5000] {
            let root = crate::capture_history::store::fixture::Root::new();
            let profile = Some(root.path());
            drop(write_flag(profile).unwrap());
            let pending = Pending::new();
            ICONS.with(|cell| {
                *cell.borrow_mut() = IconState {
                    temp_depth: 1,
                    temp_method: Some(HideMethod::ListViewWindow),
                    profile_dir: Some(root.path().to_owned()),
                    ..Default::default()
                }
            });
            let mut guard = TempHideGuard { active: true };
            let elapsed = std::cell::Cell::new(0);
            guard.release(
                |dir, method| {
                    assert_eq!(method, HideMethod::ListViewWindow);
                    let timeout = LIST_HIDE_WAIT_STEPS as u64 * 3 * LIST_HIDE_WAIT_MS;
                    elapsed.set(delay.min(timeout));
                    if delay > timeout {
                        return false;
                    }
                    remove_flag(dir);
                    true
                },
                |dir, method| {
                    assert_eq!(dir.as_deref(), profile);
                    assert!(read_flag(profile).is_some());
                    let generation = pending.replace(Some(method)).0;
                    pending.retry(
                        generation,
                        |ms| {
                            elapsed.set(elapsed.get() + ms);
                            true
                        },
                        |method| {
                            assert_eq!(method, HideMethod::ListViewWindow);
                            if elapsed.get() < delay {
                                return false;
                            }
                            remove_flag(profile);
                            true
                        },
                    );
                },
            );
            assert_eq!(
                elapsed.get(),
                match delay {
                    120 => 120,
                    300 => 380,
                    _ => 4580,
                }
            );
            assert_eq!(read_flag(profile).is_some(), delay == 5000);
            assert_eq!(pending.replace(None).1.is_some(), delay == 5000);
            assert!(!is_manually_hidden());
            ICONS.with(|cell| *cell.borrow_mut() = IconState::default());
        }
    }

    #[test]
    fn new_capture_reclaims_exact_method_and_stops_old_restore() {
        for method in [HideMethod::ListViewWindow, HideMethod::ExplorerCommand] {
            let pending = Pending::new();
            let generation = pending.replace(Some(method)).0;
            let mut attempts = 0;
            pending.retry(
                generation,
                |delay| {
                    if delay == 500 {
                        assert_eq!(pending.replace(None).1, Some(method));
                    }
                    true
                },
                |_| {
                    attempts += 1;
                    false
                },
            );
            assert_eq!(attempts, 1);
            assert!(!pending.wait(generation, 2500));
        }
    }
}
