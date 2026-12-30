//! A scrolling session outlives the picker, not the application. Keep the
//! worker and stable dialog input alive until the HWND callback has unwound.
use super::*;
use crate::desktop::{self, capture_input, State};
use otter_core::wave3_prefs::LongCapturePrefs;
use std::rc::Rc;

#[derive(Clone, Default)]
pub(in crate::desktop) struct Recorder(Rc<RefCell<Option<Active>>>);

struct Active {
    // Drop the hooks and windows before the dialog's borrowed input.
    panel: overlay::Panel,
    input: Box<Input>,
    region: Region,
    initial: LongCapturePrefs,
    gate: long_capture_source::SampleGate,
    _hidden: capture_input::Hidden,
}

impl Recorder {
    pub(in crate::desktop) fn occupied(&self) -> bool {
        self.0.borrow().is_some()
    }
    pub(in crate::desktop) fn pause(&self) -> Option<long_capture_source::Pause> {
        self.0.borrow().as_ref().map(|active| {
            let pause = active.gate.pause();
            unsafe {
                overlay::navigation::release(active.panel.window.0, &active.input);
            }
            active.input.recording.trim.end(true);
            active.input.recording.nav.clear();
            pause
        })
    }
    pub(in crate::desktop::capture_input) unsafe fn start(
        &self,
        state: &State,
        rect: RECT,
        hidden: capture_input::Hidden,
        icons: desktop::desktop_icons::TempHideGuard,
    ) -> Result<()> {
        let initial = state.long_capture_prefs.get();
        let gate = long_capture_source::SampleGate::default();
        let (mut input, region) =
            ui::prepare_recording(rect, &state.capture_active, initial, gate.clone())?;
        input.theme = state.appearance.ui_theme();
        self.open(input, region, gate, hidden, icons)
    }
    pub(super) unsafe fn open(
        &self,
        input: Input,
        region: Region,
        gate: long_capture_source::SampleGate,
        hidden: capture_input::Hidden,
        icons: desktop::desktop_icons::TempHideGuard,
    ) -> Result<()> {
        if self.occupied() {
            return Err(Error::from(E_ABORT));
        }
        let initial = input.recording.panoramic_prefs();
        let input = Box::new(input);
        input.finish.icons.set(Some(icons));
        // A pin used to launch the picker may close during a later screenshot.
        let panel = overlay::open(HWND::default(), &input)?;
        input.finish.detach()?;
        *self.0.borrow_mut() = Some(Active {
            panel,
            input,
            region,
            initial,
            gate,
            _hidden: hidden,
        });
        Ok(())
    }
    pub(in crate::desktop) unsafe fn finished(&self) -> bool {
        self.0.borrow().as_ref().is_some_and(|active| {
            !IsWindow(Some(active.panel.window.0)).as_bool()
                || GetWindowLongPtrW(active.panel.window.0, WINDOW_LONG_PTR_INDEX(USER))
                    != active.input.as_ref() as *const Input as isize
        })
    }
    pub(in crate::desktop) unsafe fn settle(&self, hwnd: HWND, state: &State) {
        if !self.finished()
            || !capture_input::exclusive_available(state)
            || state.open_job.borrow().is_some()
            || state.new_pin.borrow().is_some()
        {
            return;
        }
        let Some(mut active) = self.0.borrow_mut().take() else {
            return;
        };
        // WM_DESTROY already retired the original handle; never destroy a
        // recycled handle if delivery waited for another pin to finish.
        active.panel.window.0 = HWND::default();
        let desired = active.input.recording.panoramic_prefs();
        if desired != active.initial && state.long_capture_prefs.get() == active.initial {
            state.long_capture_prefs.set(desired);
            state.wave3_prefs_update_requested.set(true);
        }
        let error = active.input.error.take();
        let output = ui::output(&active.input, active.region, active.input.output.take());
        drop(active);
        let result = match (error, output) {
            (Some(error), _) => Err(Error::new(E_FAIL, error)),
            (None, Some(output)) => {
                desktop::quick_access_actions::deliver_long_recording(hwnd, state, output)
            }
            (None, None) => Ok(()),
        };
        capture_input::report_failure(hwnd, None, result);
    }
    pub(in crate::desktop) fn shutdown(&self) {
        let active = self.0.borrow_mut().take();
        drop(active);
    }
}
