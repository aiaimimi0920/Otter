//! One modeless editor per application. Neither its HWND nor its private recording
//! belongs to the pin that happened to start the recording.
use super::export_dialog::{close, deliver, layout, proc, State};
use super::*;
use crate::desktop::State as Host;
use otter_core::wave3_prefs::AutoZoomPrefs;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Default)]
pub(in crate::desktop) struct Studio {
    pub(in crate::desktop::record_entry) recorder: hud_session::Recorder,
    editor: Rc<RefCell<Option<Editor>>>,
}

struct Editor {
    window: StudioWindow,
    movie: Recording,
    region: RECT,
    initial: AutoZoomPrefs,
}

struct StudioWindow {
    hwnd: HWND,
    state: Rc<State>,
}

impl Drop for StudioWindow {
    fn drop(&mut self) {
        // WM_NCDESTROY retires the binding before Windows can reuse the handle.
        if self.state.ready.get() {
            unsafe { close(self.hwnd) };
            if self.state.ready.get() {
                // A failed destruction must never leave a live subclass pointing at freed state.
                std::mem::forget(self.state.clone());
            }
        }
    }
}

impl Studio {
    pub(in crate::desktop) fn occupied(&self) -> bool {
        self.recorder.occupied() || self.editor.borrow().is_some()
    }

    pub(in crate::desktop) fn finished(&self) -> bool {
        self.recorder.finished()
            || self
                .editor
                .borrow()
                .as_ref()
                .is_some_and(|e| !e.window.state.ready.get())
    }

    // Never hold a slot borrow across a Win32 call: activation and keyboard
    // navigation may synchronously dispatch more window messages.
    pub(super) fn hwnd(&self) -> Option<HWND> {
        if let Some(strip) = self.recorder.hwnd() {
            return Some(strip);
        }
        let slot = self.editor.borrow();
        let window = &slot.as_ref()?.window;
        window.state.ready.get().then_some(window.hwnd)
    }

    pub(in crate::desktop::record_entry) unsafe fn activate(&self) -> bool {
        if let Some(hwnd) = self.hwnd() {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
        self.occupied()
    }

    pub(in crate::desktop::record_entry) unsafe fn open(
        &self,
        host: &Host,
        movie: Recording,
        preview: preview::Preview,
        region: RECT,
    ) -> Result<()> {
        if self.occupied() {
            return Err(fail("record studio already occupied"));
        }
        let initial = host.auto_zoom_prefs.get();
        let state = Rc::new(State::with_anchor(preview, Some(region), initial));
        host.modals.register(&state.modal);
        let created = CreateDialogIndirectParamW(
            None,
            layout::template_for_anchor(state.anchor).as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(Rc::as_ptr(&state) as isize),
        );
        if let Some(error) = state.error.take() {
            return Err(error);
        }
        let hwnd = created?;
        if !state.ready.get() {
            return Err(Error::from(E_ABORT));
        }
        *self.editor.borrow_mut() = Some(Editor {
            window: StudioWindow { hwnd, state },
            movie,
            region,
            initial,
        });
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        Ok(())
    }

    pub(in crate::desktop) unsafe fn translate(&self, msg: &MSG) -> bool {
        if !(WM_KEYFIRST..=WM_KEYLAST).contains(&msg.message) {
            return false;
        }
        self.hwnd().is_some_and(|h| {
            (msg.hwnd == h || IsChild(h, msg.hwnd).as_bool()) && IsDialogMessageW(h, msg).as_bool()
        })
    }

    pub(in crate::desktop) unsafe fn settle(&self, owner: HWND, host: &Host) {
        if self.recorder.occupied() {
            if let Err(error) = self.recorder.settle(owner, host) {
                report_error(owner, error);
            }
            return;
        }
        if let Err(error) = self.settle_with(host, |region, movie, delivery| {
            publish(owner, region, movie, delivery)
        }) {
            report_error(owner, error);
        }
    }

    pub(super) fn settle_with(
        &self,
        host: &Host,
        publish: impl FnOnce(RECT, Recording, deliver::Delivery) -> Result<()>,
    ) -> Result<()> {
        if !self.finished() || !capture_input::exclusive_available(host) {
            return Ok(());
        }
        let Some(_guard) = file_dialog::Guard::begin(&host.file_dialog) else {
            return Ok(());
        };
        let Some(editor) = self.editor.take() else {
            return Ok(());
        };
        let state = &editor.window.state;
        if let Some(error) = state.error.take() {
            return Err(error);
        }
        let Some(choice) = state.choice.take() else {
            return Ok(());
        };
        let current = host.auto_zoom_prefs.get();
        let updated = state.updated_prefs(editor.initial, current);
        if updated != current {
            host.auto_zoom_prefs.set(updated);
            host.wave3_prefs_update_requested.set(true);
        }
        let delivery = deliver::Delivery {
            choice,
            stem: state.stem.take(),
            folder: state.folder.take(),
        };
        // Release all sampled frames before allocating the export pipeline.
        drop(editor.window);
        publish(editor.region, editor.movie, delivery)
    }

    pub(in crate::desktop) unsafe fn close_for_exit(&self) -> bool {
        // Do not turn an application exit into an implicit discard of a live recording.
        if self.recorder.occupied() {
            self.activate();
            return false;
        }
        if let Some(hwnd) = self.hwnd() {
            SendMessageW(hwnd, WM_CLOSE, None, None);
        }
        self.editor.borrow().as_ref().is_none_or(|editor| {
            let s = &editor.window.state;
            !s.ready.get() && s.choice.get().is_none()
        })
    }

    pub(in crate::desktop) fn shutdown(&self) {
        self.recorder.shutdown();
        drop(self.editor.take());
    }
}
