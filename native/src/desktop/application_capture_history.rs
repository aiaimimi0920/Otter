//! Capture-history application wiring; window/file/reuse operations complete only in the main message loop, without holding RefCell borrows across modal intervals.
use super::*;
use crate::desktop::capture_history_ui::{Action, Origin, Page};
use crate::desktop::open_job;
use windows::Win32::Graphics::Gdi::InvalidateRect;
#[path = "capture_history_restore.rs"]
pub(in crate::desktop) mod restore;
#[path = "capture_history_window.rs"]
pub(super) mod window;
#[path = "capture_history_worker.rs"]
pub(super) mod worker;
impl Application {
    pub(super) fn close_history_window(&mut self) -> bool {
        let Some(window) = self.history_window.take() else {
            return false;
        };
        // A cancelled encoder may still be inside WIC or file I/O. Transfer its
        // owner before dropping the HWND; only the application reaper may join it.
        if let Some(job) = window.retire_drag() {
            self.retired_edits.retire_batch_drag(job);
        }
        true
    }

    pub(in crate::desktop) fn install_capture_history(&mut self) -> Result<()> {
        let selection = crate::settings_profile::select(
            None,
            std::env::var_os("OTTER_NATIVE_PROFILE_DIR").as_deref(),
            std::env::var_os("LOCALAPPDATA").as_deref(),
            false,
        )
        .map_err(|error| Error::new(E_INVALIDARG, error))?;
        self.capture_history.install(
            selection.and_then(|selection| selection.path.parent().map(|p| p.to_path_buf())),
        );
        Ok(())
    }
    unsafe fn history_source(&self, origin: &Origin) -> Option<&DocumentWindow> {
        if let Some(document) = self
            .documents
            .iter()
            .find(|document| document.state.unit_id == origin.unit)
        {
            return (document.is_alive()
                && std::rc::Rc::ptr_eq(&document.state.file_dialog, &origin.lifetime))
            .then_some(document);
        }
        // The independent history window can outlive its source, but never redirect a stale instance of the same unit.
        self.documents.iter().find(|document| document.is_alive())
    }
    #[inline(never)]
    unsafe fn open_history_window(&mut self, origin: Origin, page: Page, visible: bool) {
        if self.session_end.paused() {
            return;
        }
        let Some(document) = self.history_source(&origin) else {
            return;
        };
        if document.state.modals.blocked() {
            return;
        }
        let view = self.capture_history.view.clone();
        let source = document.window.0;
        let window = match page {
            Page::History => window::Window::new(source, origin, view),
            _ => {
                window::Window::new_library(source, origin, view, page, self.frozen_library.clone())
            }
        };
        match window {
            Ok(window) => {
                if visible {
                    window.show();
                }
                self.history_window = Some(window);
                self.capture_history.poll();
            }
            Err(error) => {
                self.capture_history.view.borrow_mut().status = Some(crate::ui_text::format1(
                    "app-history-open-failed",
                    "error",
                    error.to_string(),
                ));
            }
        }
    }
    pub(super) unsafe fn process_capture_history(&mut self, visible: bool) {
        self.capture_history.poll();
        if self.history_window.as_ref().is_some_and(|window| {
            window
                .handle()
                .is_none_or(|hwnd| !IsWindowVisible(hwnd).as_bool())
        }) {
            self.close_history_window();
        }
        let open = self.capture_history.view.borrow_mut().open.take();
        if let Some((origin, page)) = open {
            if self
                .history_window
                .as_ref()
                .is_some_and(|w| w.page() != page)
            {
                self.close_history_window();
            }
            if let Some(window) = &self.history_window {
                if visible {
                    window.focus();
                }
            } else {
                self.open_history_window(origin, page, visible);
            }
        }
        let toggle = self.capture_history.view.borrow_mut().toggle.take();
        if let Some(origin) = toggle {
            let history = self
                .history_window
                .as_ref()
                .is_some_and(|w| w.page() == Page::History);
            self.close_history_window();
            if !history {
                self.open_history_window(origin, Page::History, visible);
            }
        }
        let action = self.capture_history.view.borrow_mut().action.take();
        if let Some((origin, action)) = action {
            if let Err(error) = self.apply_history(&origin, action) {
                self.capture_history.view.borrow_mut().status = Some(crate::ui_text::format1(
                    "app-history-operation-incomplete",
                    "error",
                    error.to_string(),
                ));
            }
        }
        if let Some(window) = &mut self.history_window {
            if let Err(error) = window.update() {
                self.capture_history.view.borrow_mut().status = Some(crate::ui_text::format1(
                    "app-history-view-not-updated",
                    "error",
                    error.to_string(),
                ));
                self.close_history_window();
            }
        }
    }
    #[inline(never)]
    unsafe fn apply_history(&mut self, origin: &Origin, action: Action) -> Result<()> {
        self.apply_history_with(origin, action, |hwnd, hex, current| {
            crate::desktop::clipboard::copy_text_checked(hwnd, hex, current)
        })
    }
    unsafe fn apply_history_with(
        &mut self,
        origin: &Origin,
        action: Action,
        copy: impl FnOnce(HWND, &str, &dyn Fn() -> bool) -> Result<()>,
    ) -> Result<()> {
        let Some(document) = self.history_source(origin) else {
            return Ok(());
        };
        if document.state.modals.blocked() || self.session_end.paused() {
            return Ok(());
        }
        let hwnd = document.window.0;
        match action {
            Action::Frozen(rows) => {
                if rows.first().is_some_and(|row| row.remove) {
                    self.request_frozen_remove_many(rows)?;
                } else {
                    let mut point = POINT::default();
                    if GetCursorPos(&mut point).is_err() {
                        // Keyboard activation can outlive the input desktop.
                        windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut point).ok()?;
                    }
                    crate::desktop::frozen_library_ui::enqueue_batch(
                        hwnd,
                        &document.state,
                        rows,
                        point,
                    )?;
                }
            }
            Action::Color(color, hex) => {
                if document.state.group_locked.get() {
                    return Ok(());
                }
                {
                    let mut canvas = document.state.canvas.borrow_mut();
                    let style = canvas.editor.style().with_color(color);
                    canvas.editor.set_style(style);
                }
                // Copy failure does not undo a successful current-color update; inject no input into user applications.
                let _ = InvalidateRect(Some(hwnd), None, false);
                copy(hwnd, &hex, &|| self.history_source(origin).is_some())?;
            }
            Action::Reuse(key, image) => {
                self.restore_history(document, vec![(key, image)])?;
            }
            Action::ReuseBatch(items) => {
                self.restore_history(document, items)?;
            }
            Action::ReuseBatchUnavailable => {
                return Err(Error::new(
                    E_FAIL,
                    crate::ui_text::text("app-history-preview-unavailable"),
                ));
            }
            Action::Recapture(last) => {
                // Close the popup first; recapture flushes DWM before opening the selector.
                self.close_history_window();
                let Some(document) = self.history_source(origin) else {
                    return Ok(());
                };
                if document.state.modals.blocked() || self.session_end.paused() {
                    return Ok(());
                }
                crate::desktop::capture_input::recapture(document.window.0, &document.state, last);
            }
            Action::Delete(key) => {
                let mut view = self.capture_history.view.borrow_mut();
                // A queued click must never remove a replacement row with the same ID.
                if let Some(id) = view.data.by_key(&key).map(|entry| entry.id.clone()) {
                    view.remove_screenshot(&id);
                }
            }
        }
        Ok(())
    }
    unsafe fn restore_history(
        &self,
        document: &DocumentWindow,
        items: Vec<(std::sync::Arc<()>, crate::image_decode::Image)>,
    ) -> Result<()> {
        let hwnd = document.window.0;
        let pins = restore::snapshot(hwnd, &self.capture_history.view.borrow(), items)?;
        open_job::start_destination(hwnd, &document.state, open_job::Input::History(pins), true)
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "capture_history_restore_tests.rs"]
mod restore_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "application_capture_history_tests.rs"]
mod tests;
