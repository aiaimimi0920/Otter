//! Prepare restore replacement only with no pending deliveries; never implicitly cancel execution or discard uncommitted user gestures.
use super::Application;
pub(super) fn services(app: &Application) -> bool {
    !app.capture_active.get()
        && app.chrome.idle()
        && !app.projection_receive.preparing()
        && !app.projection_cleanup.pending_local()
        && !app.projection_sender.pending_local()
        && app.executions.is_idle()
        && app.parameter_file_job.is_none()
        && app.input_jobs.is_empty()
        && app.execution_jobs.is_empty()
        && !app.display_composition.borrow().is_busy()
        && !app.catalog.borrow().requested
        && !app.catalog.borrow().job.is_busy()
        && !app
            .live_sessions
            .iter()
            .any(|session| session.art_pending())
}
pub(super) fn state(state: &crate::desktop::State) -> bool {
    if state.new_window.get()
        || state.art_request.borrow().is_some()
        || state.hotkey_toggle.get()
        || state.file_dialog.get()
        || state.inline_text.borrow().is_some()
        || state.new_pin.borrow().is_some()
        || state.group_request.borrow().is_some()
        || state.link_request.borrow().is_some()
        || state.link_creation.borrow().is_some()
        || state.parameter_file_request.borrow().is_some()
        || state.pending_adoption.borrow().is_some()
        || state.pending_execution.borrow().is_some()
        || state.pending_preparation.borrow().is_some()
        || state.pending_start.borrow().is_some()
        || state.execution_cancel.borrow().is_some()
        || state.execution_results.borrow().active().is_some()
        || state.copy_job.borrow().is_some()
        || state.drag.is_busy()
        || state.export.borrow().is_some()
        || state.open_job.borrow().is_some()
        || state.crop_job.borrow().is_some()
        || state.rasterize_job.borrow().is_some()
        || state.blur_job.borrow().is_busy()
        || state.spotlight_blur_job.borrow().is_busy()
        || state.erase_job.borrow().is_busy()
        || state.resize_job.borrow().is_busy()
        || state.flip_job.borrow().is_busy()
    {
        return false;
    }
    let canvas = state.canvas.borrow();
    canvas.editor.draft().is_none()
        // An angle keeps its uncommitted first arm after releasing mouse capture.
        && !canvas.ruler.list.has_draft()
        && canvas.drag.is_none()
        && canvas.draft_pointer.is_none()
        && canvas.crop_drag.is_none()
        && canvas.crop_pending.is_none()
        && canvas.path_drag.is_none()
        && canvas.rotation_drag.is_none()
        && canvas.scale_drag.is_none()
        && canvas.opacity_drag.is_none()
        && canvas.layer_canvas_drag.is_none()
        && canvas.layer_edit_pending.is_none()
        && canvas.scale_pending.is_none()
        && canvas.scale_display_revision.is_none()
        && canvas.selection_drag.is_none()
        && canvas.marquee.is_none()
        && canvas.selection_effect_preview.is_none()
        && canvas.group_preview.is_empty()
        && canvas.erase_gesture.is_none()
        && canvas.erase_pending.is_none()
        && canvas.erase_display.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queued_requests_and_preview_gestures_block_without_being_consumed() {
        let source = crate::desktop::State::new(None, false).unwrap();
        assert!(state(&source));
        for flag in [
            &source.new_window,
            &source.hotkey_toggle,
            &source.file_dialog,
        ] {
            flag.set(true);
            assert!(!state(&source));
            assert!(flag.get());
            flag.set(false);
        }
        source.canvas.borrow_mut().selection_drag = Some((Default::default(), Default::default()));
        assert!(!state(&source));
        assert!(source.canvas.borrow().selection_drag.is_some());
        source.canvas.borrow_mut().selection_drag = None;
        source.canvas.borrow_mut().scale_display_revision = Some(0);
        assert!(!state(&source));
        source.canvas.borrow_mut().scale_display_revision = None;
        let request = crate::graph_requests::Request {
            id: crate::workspace_id::UnitId::parse("synthetic-request").unwrap(),
            generation: 1,
        };
        source.execution_results.borrow_mut().begin(request.clone());
        assert!(!state(&source));
        assert_eq!(source.execution_results.borrow().active(), Some(&request));
        assert!(source.execution_results.borrow_mut().cancel(&request));
        assert!(state(&source));
    }

    #[test]
    fn local_angle_preserves_draft_and_invalidates_restoration_and_projection_but_not_output() {
        use super::super::document::Document;
        use crate::desktop::{
            self as d, application::projection::receive::present::Visual,
            document_window::DocumentWindow,
        };
        use otter_core::pixel_rulers::{Kind, Visibility};
        use windows::Win32::{
            Foundation::{E_ABORT, LPARAM, WPARAM},
            UI::{Input::KeyboardAndMouse::GetCapture, WindowsAndMessaging::*},
        };
        d::workspace_window_fixture::with_private_input_desktop(|| unsafe {
            let _com = d::Apartment::new().unwrap();
            let pin = d::State::new(
                Some(crate::image_decode::Image {
                    width: 96,
                    height: 96,
                    pixels: [17, 33, 49, 255].repeat(96 * 96).into(),
                }),
                true,
            )
            .unwrap();
            pin.canvas.borrow_mut().software_renderer = true;
            let doc = DocumentWindow::create(d::workspace_window_fixture::register(), pin, false)
                .unwrap();
            let hwnd = doc.window.0;
            doc.show_content(SW_SHOWNOACTIVATE);
            d::context_menu::execute(hwnd, &doc.state, d::pixel_ruler_hud::TOGGLE).unwrap();
            {
                let mut c = doc.state.canvas.borrow_mut();
                c.ruler.list.kind = Kind::Angle;
                c.ruler.list.set_visibility(Visibility::Always);
            }
            let original = Document::capture(&doc).unwrap();
            let visual = Visual::capture(&doc).unwrap();
            let output = d::display_snapshot::Stamp::capture(&doc.state.canvas.borrow(), None);
            let send = |msg, x: i32, y: i32| {
                SendMessageW(
                    hwnd,
                    msg,
                    Some(WPARAM(0)),
                    Some(LPARAM(x as isize | (y as isize) << 16)),
                )
            };
            let draft = || doc.state.canvas.borrow().ruler.list.draft_mark().cloned();
            let assert_busy = || {
                let pending = draft().unwrap();
                assert!(!state(&doc.state));
                assert_eq!(Document::capture(&doc).err().unwrap().code(), E_ABORT);
                assert_eq!(original.mismatch(&doc), Some("busy"));
                assert_eq!(draft(), Some(pending), "guards must not consume the draft");
                assert!(output.matches(&doc.state.canvas.borrow(), None));
            };
            assert!(original.matches(&doc));
            send(WM_LBUTTONDOWN, 16, 20);
            assert_eq!(GetCapture(), hwnd);
            assert_busy();
            send(WM_LBUTTONUP, 72, 20);
            assert_ne!(GetCapture(), hwnd);
            assert_busy();
            send(WM_MOUSEMOVE, 72, 68);
            let expected = draft().unwrap();
            send(WM_LBUTTONDOWN, 72, 68);
            send(WM_LBUTTONUP, 72, 68);
            assert!(draft().is_none());
            assert!(state(&doc.state));
            assert_eq!(original.mismatch(&doc), Some("display"));
            assert!(Document::capture(&doc).unwrap().matches(&doc));
            let confirmed = doc.state.canvas.borrow().confirmed_paints;
            assert_eq!(visual.present(&doc).unwrap_err().code(), E_ABORT);
            let c = doc.state.canvas.borrow();
            assert_eq!(c.confirmed_paints, confirmed);
            assert_eq!(c.ruler.list.marks.as_slice(), &[expected]);
            assert!(output.matches(&c, None));
        });
    }
}
