//! Local feedback on the excluded strip. No input text, key values, pointer
//! positions, arbitrary labels or capture-plane data enter this module.
use super::*;
use std::{cell::Cell, sync::Mutex};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
pub(super) const RESUMED: usize = 12; // completed resume branch of the strip
pub(super) const ENDED: u32 = WM_APP + 0x375;
#[derive(Default)]
pub(super) struct Proof {
    ticket: AtomicU64,
    confirmed: AtomicU64,
    ended: AtomicBool,
    recipient: Mutex<Option<isize>>,
}
impl Proof {
    pub(super) fn ticket(&self) -> u64 {
        self.ticket.load(Ordering::Acquire)
    }
    pub(super) fn admitted(&self, ticket: u64) {
        if ticket != 0
            && !self.ended.load(Ordering::Acquire)
            && self.confirmed.load(Ordering::Relaxed) != ticket
        {
            self.confirmed.store(ticket, Ordering::Release);
        }
    }
    pub(super) fn guard(&self) -> Lifetime<'_> {
        Lifetime(self)
    }
    pub(super) fn ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }
}
pub(super) struct Lifetime<'a>(&'a Proof);
impl Drop for Lifetime<'_> {
    fn drop(&mut self) {
        self.0.ended.store(true, Ordering::Release);
        // No payload. Detach under the same lock before HWND destruction.
        let owner = self.0.recipient.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(raw) = *owner {
            unsafe {
                let _ = PostMessageW(Some(HWND(raw as *mut _)), ENDED, WPARAM(0), LPARAM(0));
            }
        }
    }
}
pub(super) unsafe fn own_button(h: HWND, wp: WPARAM, lp: LPARAM) -> bool {
    let id = wp.0 & 0xffff;
    if wp.0 >> 16 != BN_CLICKED as usize
        || lp.0 == 0
        || !matches!(id, 2 | 11..=15 | 18 | 19 | 23..=29 | 32..=34)
    {
        return false;
    }
    GetDlgItem(Some(h), id as i32)
        .is_ok_and(|b| b.0 as isize == lp.0 && IsWindowEnabled(b).as_bool())
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    Start,
    Resume,
}
impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Start => "record-hint-started",
            Self::Resume => "record-hint-resumed",
        }
    }
}
fn action(id: usize) -> Option<Action> {
    match id {
        COMMAND => Some(Action::Start),
        RESUMED => Some(Action::Resume),
        _ => None,
    }
}
pub(super) unsafe fn protected(h: HWND) -> Result<()> {
    let mut affinity = 0;
    GetWindowDisplayAffinity(h, &mut affinity)?;
    if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
        return Err(Error::from(E_ACCESSDENIED));
    }
    Ok(())
}
#[derive(Default)]
pub(super) struct Display {
    enabled: Cell<bool>,
    sequence: Cell<u64>,
    pulse: Cell<Option<(Action, Instant)>>,
    shown: Cell<bool>,
}
impl Display {
    pub(super) unsafe fn symbol(&self, h: HWND, p: &Proof, now: Instant) -> Option<Action> {
        let (a, since) = self.pulse.get()?;
        let ticket = p.ticket();
        (self.enabled.get()
            && self.shown.get()
            && !p.ended()
            && ticket != 0
            && ticket == self.sequence.get()
            && p.confirmed.load(Ordering::Acquire) == ticket
            && now.checked_duration_since(since)? < Duration::from_millis(900)
            && self.require_proof(h, p, protected(h)).is_ok())
        .then_some(a)
    }
    pub(super) unsafe fn require_proof(
        &self,
        h: HWND,
        p: &Proof,
        result: Result<()>,
    ) -> Result<()> {
        if result.is_err() {
            self.revoke(h, p);
        }
        result
    }
    pub(super) unsafe fn toggle(&self, h: HWND, p: &Proof) -> Result<()> {
        if self.enabled.get() || p.ended() {
            self.revoke(h, p);
        } else {
            self.require_proof(h, p, protected(h))?;
            *p.recipient.lock().unwrap_or_else(|e| e.into_inner()) = Some(h.0 as isize);
            self.enabled.set(true);
            SendDlgItemMessageW(h, 15, BM_SETCHECK, WPARAM(1), LPARAM(0));
        }
        Ok(())
    }
    pub(super) unsafe fn clear(&self, h: HWND, p: &Proof) {
        p.ticket.store(0, Ordering::Release);
        self.pulse.set(None);
        if self.shown.replace(false) {
            let _ = SetDlgItemTextW(h, 16, w!(""));
            hud::badge::refresh(h);
        }
    }
    pub(super) unsafe fn revoke(&self, h: HWND, p: &Proof) {
        self.clear(h, p);
        *p.recipient.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if self.enabled.replace(false) {
            SendDlgItemMessageW(h, 15, BM_SETCHECK, WPARAM(0), LPARAM(0));
        }
    }
    pub(super) unsafe fn executed(&self, h: HWND, p: &Proof, id: usize) -> Result<()> {
        let Some(key) = action(id) else { return Ok(()) };
        if !self.enabled.get() || p.ended() {
            return Ok(());
        }
        self.require_proof(h, p, protected(h))?;
        self.clear(h, p);
        let next = self
            .sequence
            .get()
            .checked_add(1)
            .ok_or_else(|| Error::from(E_ABORT))?;
        self.sequence.set(next);
        self.pulse.set(Some((key, Instant::now())));
        p.ticket.store(next, Ordering::Release);
        Ok(())
    }
    pub(super) unsafe fn refresh(&self, h: HWND, p: &Proof) -> Result<()> {
        if !self.enabled.get() {
            return Ok(());
        }
        if p.ended() {
            self.revoke(h, p);
            return Ok(());
        }
        self.require_proof(h, p, protected(h))?;
        if let Some((key, at)) = self.pulse.get() {
            if at.elapsed() >= Duration::from_millis(900) {
                self.clear(h, p);
            } else if !self.shown.get()
                && p.confirmed.load(Ordering::Acquire) == self.sequence.get()
            {
                self.shown.set(true);
                SetDlgItemTextW(h, 16, &HSTRING::from(ui_text::text(key.label())))?;
                hud::badge::refresh(h);
            }
        }
        Ok(())
    }
}
