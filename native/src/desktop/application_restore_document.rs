//! Per-window restore-transaction credentials, shared by original workspace and hidden candidates without retaining pixel copies.
use super::{idle, *};
use crate::desktop::{configuration_stamp, display_snapshot, loom_result_state::OutputStamp};

#[derive(PartialEq)]
struct Presentation {
    node_settings: crate::unit_node_settings::Settings,
    viewport: crate::viewport::Viewport,
    pinned: bool,
    window_opacity: f32,
    normal_opacity: f32,
    mini_opacity: f32,
    mini: Option<(crate::session_minified::Views, crate::crop_geometry::Size)>,
    restore: Option<crate::minified_transition::Transition>,
    locked: bool,
    pin_locked: bool,
    hidden: bool,
    global_capture: bool,
    global_long_capture: bool,
    global_live_capture: bool,
    art: bool,
}

impl Presentation {
    fn capture(state: &crate::desktop::State) -> Self {
        let canvas = state.canvas.borrow();
        Self {
            node_settings: state.node_settings.get(),
            viewport: canvas.viewport,
            pinned: canvas.pinned,
            window_opacity: canvas.window_opacity,
            normal_opacity: canvas.normal_opacity,
            mini_opacity: canvas.minified_opacity,
            mini: canvas.minified.as_ref().map(|mini| mini.geometry()),
            restore: canvas.minified_restore,
            locked: state.group_locked.get(),
            pin_locked: state.pin_locked.get(),
            hidden: state.group_hidden.get(),
            global_capture: state.global_capture.get(),
            global_long_capture: state.global_long_capture.get(),
            global_live_capture: state.global_live_capture.get(),
            art: state.is_art(),
        }
    }
}
pub(in crate::desktop) struct Document {
    extensions: crate::desktop::extension_document::Stamp,
    unit: crate::workspace_id::UnitId,
    window: HWND,
    rect: RECT,
    dpi: u32,
    display: display_snapshot::Stamp,
    configuration: configuration_stamp::Stamp,
    projection_edit: Option<crate::desktop::projection_edit_workspace::Stamp>,
    output: OutputStamp,
    presentation: Presentation,
}
impl Document {
    pub(in crate::desktop) unsafe fn capture(doc: &DocumentWindow) -> Result<Self> {
        if !doc.is_alive() || !idle::state(&doc.state) {
            return Err(Error::new(E_ABORT, "Restoration window is closed or busy"));
        }
        let mut rect = RECT::default();
        GetWindowRect(doc.window.0, &mut rect)?;
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(doc.window.0);
        if dpi == 0 {
            return Err(Error::new(E_ABORT, "Window DPI is unavailable"));
        }
        Ok(Self {
            extensions: doc.state.extension_document.borrow().stamp(),
            unit: doc.state.unit_id.clone(),
            window: doc.window.0,
            rect,
            dpi,
            // Replacement and projection validate the local presentation, not just exported pixels.
            display: display_snapshot::Stamp::presentation(
                &doc.state.canvas.borrow(),
                doc.state.resolved_display.borrow().as_ref(),
            ),
            configuration: configuration_stamp::Stamp::capture(&doc.state),
            projection_edit: crate::desktop::projection_edit_workspace::stamp(
                doc.state.projection_edit.borrow().as_ref(),
            ),
            output: doc.state.execution_results.borrow().output_stamp(),
            presentation: Presentation::capture(&doc.state),
        })
    }
    pub(super) fn geometry(&self) -> (RECT, u32) {
        (self.rect, self.dpi)
    }
    pub(in crate::desktop) unsafe fn matches(&self, doc: &DocumentWindow) -> bool {
        self.mismatch(doc).is_none()
    }
    /// Return the first mismatch category; diagnostics reuse the same fence, not a separate looser condition set.
    pub(in crate::desktop) unsafe fn mismatch(&self, doc: &DocumentWindow) -> Option<&'static str> {
        self.mismatch_using(doc, None)
    }
    pub(super) unsafe fn matches_observed(
        &self,
        doc: &DocumentWindow,
        rect: RECT,
        dpi: u32,
    ) -> bool {
        self.mismatch_using(doc, Some((rect, dpi))).is_none()
    }
    unsafe fn mismatch_using(
        &self,
        doc: &DocumentWindow,
        geometry: Option<(RECT, u32)>,
    ) -> Option<&'static str> {
        macro_rules! require {
            ($condition:expr, $reason:literal) => {
                if !$condition {
                    return Some($reason);
                }
            };
        }
        require!(self.unit == doc.state.unit_id, "unit");
        require!(
            self.extensions
                .matches(&doc.state.extension_document.borrow()),
            "extensions"
        );
        require!(self.window == doc.window.0, "window");
        require!(doc.is_alive(), "lifetime");
        require!(idle::state(&doc.state), "busy");
        if let Some((rect, dpi)) = geometry {
            require!(rect == self.rect, "window-rect");
            require!(dpi == self.dpi, "dpi");
        } else {
            let mut rect = RECT::default();
            require!(
                GetWindowRect(doc.window.0, &mut rect).is_ok(),
                "window-rect-query"
            );
            require!(rect == self.rect, "window-rect");
            require!(
                windows::Win32::UI::HiDpi::GetDpiForWindow(doc.window.0) == self.dpi,
                "dpi"
            );
        }
        require!(
            self.display.matches(
                &doc.state.canvas.borrow(),
                doc.state.resolved_display.borrow().as_ref(),
            ),
            "display"
        );
        require!(self.configuration.matches(&doc.state), "configuration");
        require!(
            self.projection_edit
                == crate::desktop::projection_edit_workspace::stamp(
                    doc.state.projection_edit.borrow().as_ref()
                ),
            "projection-edit"
        );
        require!(
            self.output.matches(&doc.state.execution_results.borrow()),
            "output"
        );
        let presentation = Presentation::capture(&doc.state);
        require!(
            self.presentation.viewport == presentation.viewport,
            "viewport"
        );
        require!(self.presentation == presentation, "presentation");
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{Apartment, State};

    #[test]
    fn restoration_document_diagnostics_preserve_first_mismatch_and_reject_all_changed_guards() {
        let _serial = crate::loom_bridge_client::tests::execution_job::SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _com = Apartment::new().unwrap();
        unsafe {
            let instance = crate::desktop::workspace_window_fixture::register();
            let doc =
                DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
            let check = |guard: &Document, expected: Option<&str>| {
                assert_eq!(guard.mismatch(&doc), expected);
                assert_eq!(guard.matches(&doc), expected.is_none());
            };
            let mut guard = Document::capture(&doc).unwrap();
            check(&guard, None);
            assert!(guard.matches_observed(&doc, guard.rect, guard.dpi));
            assert!(!guard.matches_observed(&doc, guard.rect, guard.dpi + 1));
            guard.rect.left -= 1;
            guard.dpi = guard.dpi.saturating_add(1);
            guard.presentation.viewport.origin.x += 1.0;
            check(&guard, Some("window-rect"));
            doc.state.new_window.set(true);
            check(&guard, Some("busy"));
            assert!(doc.state.new_window.get()); // Diagnostics do not consume pending requests.
            doc.state.new_window.set(false);
            guard.rect.left += 1;
            check(&guard, Some("dpi"));
            guard.dpi -= 1;
            check(&guard, Some("viewport"));
            guard.presentation.viewport.origin.x -= 1.0;
            check(&guard, None);
            doc.state.canvas.borrow_mut().normal_opacity = 0.5;
            check(&guard, Some("display"));
            doc.state.canvas.borrow_mut().normal_opacity = guard.presentation.normal_opacity;
            check(&guard, None);
            doc.state.group_hidden.set(!guard.presentation.hidden);
            check(&guard, Some("presentation"));
            doc.state.group_hidden.set(guard.presentation.hidden);
            check(&guard, None);
            let (rect, dpi) = guard.geometry();
            assert_eq!(
                dpi,
                windows::Win32::UI::HiDpi::GetDpiForWindow(doc.window.0)
            );
            SetWindowPos(
                doc.window.0,
                None,
                rect.left + 7,
                rect.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .unwrap();
            check(&guard, Some("window-rect"));
            assert_eq!(guard.geometry(), (rect, dpi));
        }
    }
}
