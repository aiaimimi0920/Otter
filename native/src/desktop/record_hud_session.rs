//! Application-owned recording lifetime. The normal host pump remains available
//! to dispatch screenshots and create their pins while the worker is recording.
use super::hud::{proc, template, Hud};
use super::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Default)]
pub(in crate::desktop::record_entry) struct Recorder(Rc<RefCell<Option<Active>>>);

struct Active {
    hud: Rc<Hud>,
    initial_zoom: bool,
    _icons: TempHideGuard,
}

impl Drop for Active {
    fn drop(&mut self) {
        if let Some(job) = self.hud.job.borrow().as_ref() {
            job.cancel();
        }
        if let Some(hwnd) = self.hud.ui.hwnd.get() {
            // WM_NCDESTROY clears the binding. Never free callback data for a live HWND.
            if let Err(error) = unsafe { DestroyWindow(hwnd) } {
                eprintln!("native-record-hud-close: {error}");
                if self.hud.ui.hwnd.get().is_some() {
                    std::mem::forget(self.hud.clone());
                }
            }
        }
    }
}

impl Recorder {
    pub(in crate::desktop::record_entry) fn occupied(&self) -> bool {
        self.0.borrow().is_some()
    }

    pub(in crate::desktop::record_entry) fn hwnd(&self) -> Option<HWND> {
        self.0.borrow().as_ref()?.hud.ui.hwnd.get()
    }

    pub(in crate::desktop::record_entry) fn finished(&self) -> bool {
        self.occupied() && self.hwnd().is_none()
    }

    pub(in crate::desktop::record_entry) unsafe fn open(
        &self,
        host: &State,
        hud: Hud,
        icons: TempHideGuard,
    ) -> Result<()> {
        if host.record_studio.occupied() {
            return Err(fail("recording already active"));
        }
        let active = Active {
            initial_zoom: host.auto_zoom_prefs.get().enabled,
            hud: Rc::new(hud),
            _icons: icons,
        };
        // Keep selection and countdown exclusive. Only a successfully started
        // worker releases this gate; real file dialogs retain their own guards.
        active.hud.ui.preparing.set(true);
        host.modals.register(&active.hud.ui.preparing);
        let created = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(Rc::as_ptr(&active.hud) as isize),
        );
        if let Some(result) = active.hud.output.take() {
            result?;
            return Err(Error::from(E_ABORT));
        }
        let hwnd = created?;
        if active.hud.ui.hwnd.get() != Some(hwnd) {
            return Err(Error::from(E_ABORT));
        }
        *self.0.borrow_mut() = Some(active);
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        Ok(())
    }

    pub(in crate::desktop::record_entry) unsafe fn settle(
        &self,
        owner: HWND,
        host: &State,
    ) -> Result<()> {
        // Stop can arrive while Ctrl+1 is selecting. Defer delivery until that
        // picker has returned, then consume the sealed recording exactly once.
        if !self.finished() || !capture_input::exclusive_available(host) {
            return Ok(());
        }
        let Some(_capture) = file_dialog::Guard::begin(&host.capture_active) else {
            return Ok(());
        };
        let Some(_dialog) = file_dialog::Guard::begin(&host.file_dialog) else {
            return Ok(());
        };
        let Some(active) = self.0.take() else {
            return Ok(());
        };
        let Some(movie) = active.hud.output.take().transpose()?.flatten() else {
            return Ok(());
        };
        let rect = active.hud.active_rect();
        let enabled = active.hud.flags.auto_zoom_enabled.load(Ordering::Acquire);
        let initial = active.initial_zoom;
        drop(active);
        finish_recording(owner, host, movie, rect, initial, enabled)
    }

    pub(in crate::desktop::record_entry) fn shutdown(&self) {
        drop(self.0.take());
    }
}
