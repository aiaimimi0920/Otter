//! Volatile permission for one local recording output. Not a frame clearance.
//! Each HUD/worker pair owns new Controls; neither settings nor export paths
//! identify a session. A replaced target must get a new output identity.
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct LocalOutput(Arc<()>);
#[derive(Clone)]
pub(super) struct Ticket(Arc<()>);

#[derive(Default)]
enum State {
    #[default]
    Off,
    Granted(Ticket),
    Ended,
}

#[derive(Default)]
pub(super) struct Consent {
    pub(super) target: LocalOutput,
    state: Mutex<State>,
}

impl Consent {
    pub(super) fn grant(&self, target: &LocalOutput) -> Option<Ticket> {
        if !Arc::ptr_eq(&self.target.0, &target.0) {
            return None;
        }
        let mut state = self.state.lock().ok()?;
        if !matches!(*state, State::Off) {
            return None;
        }
        let ticket = Ticket(Arc::new(()));
        *state = State::Granted(ticket.clone());
        Some(ticket)
    }

    pub(super) fn current(&self, target: &LocalOutput, ticket: &Ticket) -> bool {
        Arc::ptr_eq(&self.target.0, &target.0)
            && self.state.lock().is_ok_and(
                |state| matches!(&*state, State::Granted(t) if Arc::ptr_eq(&t.0, &ticket.0)),
            )
    }

    pub(super) fn revoke(&self) {
        if let Ok(mut state) = self.state.lock() {
            if matches!(*state, State::Granted(_)) {
                *state = State::Off;
            }
        }
    }

    pub(super) fn end(&self) {
        if let Ok(mut state) = self.state.lock() {
            *state = State::Ended;
        }
    }

    pub(super) fn lifetime(&self) -> Lifetime<'_> {
        Lifetime(self)
    }
}

pub(super) struct Lifetime<'a>(&'a Consent);
impl Drop for Lifetime<'_> {
    fn drop(&mut self) {
        self.0.end();
    }
}

// The checkbox never controls the compositor. Its unchecked state is not an
// authority either: only a protected, explicit click can issue a fresh grant.
use super::{hints, Controls};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{SendDlgItemMessageW, BM_GETCHECK, BM_SETCHECK};
pub(super) unsafe fn clear(h: HWND, flags: &Controls) {
    flags.burn.revoke();
    SendDlgItemMessageW(h, 18, BM_SETCHECK, WPARAM(0), LPARAM(0));
}
pub(super) unsafe fn click(h: HWND, flags: &Controls) -> Result<()> {
    if SendDlgItemMessageW(h, 18, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 != 0 {
        clear(h, flags);
    } else {
        hints::protected(h)?;
        let owner = &flags.burn;
        if let Some(ticket) = owner.grant(&owner.target) {
            let checked = owner.current(&owner.target, &ticket);
            SendDlgItemMessageW(h, 18, BM_SETCHECK, WPARAM(usize::from(checked)), LPARAM(0));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consent_cannot_follow_another_session_output_or_survive_regrant_and_end() {
        let a = Consent::default();
        let b = Consent::default();
        let lifetime = a.lifetime();
        let old = a.grant(&a.target).unwrap();
        assert!(a.current(&a.target, &old));
        assert!(a.grant(&b.target).is_none());
        assert!(!a.current(&b.target, &old));
        let other = b.grant(&b.target).unwrap();
        assert!(!b.current(&b.target, &old));
        assert!(!a.current(&a.target, &other));
        a.revoke();
        assert!(!a.current(&a.target, &old));
        let new = a.grant(&a.target).unwrap();
        assert!(!a.current(&a.target, &old));
        assert!(a.current(&a.target, &new));
        drop(lifetime);
        a.revoke();
        assert!(!a.current(&a.target, &new));
        assert!(a.grant(&a.target).is_none());
        assert!(b.current(&b.target, &other));
    }
}
