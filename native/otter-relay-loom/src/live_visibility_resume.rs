//! User restores recalled/minimized A from B: fresh snapshot/restoration ACK precede transparent background rendering again.
use super::*;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
impl Protection {
    pub fn recalled(&self) -> bool {
        self.source.recalled.get()
    }
    pub fn needs_background_resume(&self) -> bool {
        if !self.source.recalled.get() {
            return false;
        }
        let hwnd = self.source.target.hwnd();
        unsafe {
            IsIconic(hwnd).as_bool()
                || (self.source.was_visible && !IsWindowVisible(hwnd).as_bool())
        }
    }
}
impl Owner {
    /// Re-register transparent DWM background rendering when a recalled source is minimized or hidden to tray (`SW_HIDE`).
    pub fn resume_minimized(&mut self, protection: &Protection) -> io::Result<bool> {
        if self.closing {
            return Err(io::Error::other("Live recovery is closing"));
        }
        let source = &protection.source;
        if !self.sources.iter().any(|owned| Rc::ptr_eq(owned, source)) {
            return Err(io::Error::other("Live recovery source is not owned"));
        }
        source.target.validate().map_err(io::Error::other)?;
        if !protection.needs_background_resume() {
            return Ok(true);
        }
        if self.draining || !source.ticket.borrow().retired() {
            return Ok(false);
        }
        // Old-record retirement is ACKed; clear its registry slot without overwriting the user's new minimized state with an old visible snapshot.
        self.registry
            .restore_source(&source.target)
            .map_err(io::Error::other)?;
        let snapshot = Snapshot::read(&source.target).map_err(io::Error::other)?;
        let record = snapshot.recovery_record().map_err(io::Error::other)?;
        #[cfg(any(test, feature = "test-support"))]
        let watch = !self.simulated_input;
        #[cfg(not(any(test, feature = "test-support")))]
        let watch = true;
        if watch && self.watcher.is_none() {
            self.watcher =
                Some(crate::live_reclaim_watch::Watcher::install().map_err(io::Error::other)?);
        }
        if self.journal.is_none() {
            #[cfg(any(test, feature = "test-support"))]
            let journal = if self.simulated_input {
                Journal::fixture()
            } else {
                Journal::start()?
            };
            #[cfg(not(any(test, feature = "test-support")))]
            let journal = Journal::start()?;
            self.journal = Some(journal);
        }
        let ticket = self.journal.as_mut().unwrap().register(record)?;
        // All same-source peers share original Source; no separate parallel lease or omission of other B windows' restoration protection.
        *source.ticket.borrow_mut() = ticket;
        *source.snapshot.borrow_mut() = Some(snapshot);
        source.armed.set(false);
        *source.activation.borrow_mut() = None;
        source.recalled.set(false);
        Ok(true)
    }
}
