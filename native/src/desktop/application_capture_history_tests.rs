//! Real hidden Application: capture commit -> background history -> new pin from thumbnail; failures and ordinary opens never enter history.
use super::*;
struct Environment {
    instance: HINSTANCE,
    _com: crate::desktop::Apartment,
    _serial: std::sync::MutexGuard<'static, ()>,
}
impl Environment {
    unsafe fn new() -> Self {
        let serial = crate::loom_bridge_client::tests::execution_job::SERIAL
            .lock()
            .unwrap();
        let com = crate::desktop::Apartment::new().unwrap();
        let instance = crate::desktop::workspace_window_fixture::register();
        Self {
            instance,
            _com: com,
            _serial: serial,
        }
    }
    unsafe fn app(&self) -> Application {
        let initial =
            DocumentWindow::create(self.instance, State::new(None, false).unwrap(), false).unwrap();
        Application::new(self.instance, initial)
    }
}
fn prepared(captured: bool) -> crate::desktop::open_image::PreparedDocument {
    let image = crate::image_decode::Image {
        width: 480,
        height: 240,
        pixels: [10, 20, 30, 255].repeat(480 * 240).into(),
    };
    let mut prepared =
        crate::desktop::open_image::PreparedDocument::from_image(image, true).unwrap();
    prepared.record_history = captured;
    if captured {
        let metadata =
            crate::capture_job::Context::region(None, 480, 240, "gdi").metadata(false, false);
        prepared.capture_source = Some(
            crate::desktop::canvas::CaptureSource::from_session(&metadata.to_string()).unwrap(),
        );
    }
    prepared
}
#[test]
fn capture_edit_intent_shows_one_new_pin_with_prepared_edit_strip() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let env = Environment::new();
        let mut app = env.app();
        let mut pin = prepared(true);
        pin.edit_on_open = true;
        app.add_prepared(vec![pin], true).unwrap();
        assert_eq!(app.documents.len(), 2);
        let target = &app.documents[1];
        assert!(target.state.canvas.borrow().pinned);
        assert!(IsWindowVisible(target.panel.0).as_bool());
        assert!(neuro_mini_ui::is_toolbar(target.panel.0));
        assert_eq!(
            target.state.canvas.borrow().tool,
            crate::editor::Tool::Select
        );
        let host = target.window.0;
        let button = GetDlgItem(Some(target.panel.0), 0x6101).unwrap();
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let dispatch = |app: &mut Application, hwnd, id, key, lp| {
            PostMessageW(Some(hwnd), id, WPARAM(key), LPARAM(lp)).unwrap();
            let mut msg = MSG::default();
            assert!(PeekMessageW(&mut msg, Some(hwnd), id, id, PM_REMOVE).as_bool());
            app.dispatch_local_message(&msg);
        };
        let rect = || {
            let mut r = RECT::default();
            GetWindowRect(host, &mut r).unwrap();
            r
        };
        let initial = rect();
        // Never allow DefWindowProc's modal system-menu loop on a test desktop.
        // Observe what the OS requests after the *whole* Alt chord instead.
        unsafe extern "system" fn watch_menu(
            h: HWND,
            m: u32,
            w: WPARAM,
            l: LPARAM,
            _: usize,
            data: usize,
        ) -> LRESULT {
            if m == WM_SYSCOMMAND && w.0 & 0xfff0 == SC_KEYMENU as usize {
                (*(data as *const std::cell::Cell<bool>)).set(true);
                return LRESULT(0);
            }
            windows::Win32::UI::Shell::DefSubclassProc(h, m, w, l)
        }
        let menu = std::cell::Cell::new(false);
        let panel = target.panel.0;
        for hwnd in [host, panel, button] {
            windows::Win32::UI::Shell::SetWindowSubclass(
                hwnd,
                Some(watch_menu),
                17,
                &menu as *const _ as usize,
            )
            .ok()
            .unwrap();
        }
        let _ = SetFocus(Some(button));
        assert_eq!(GetFocus(), button);
        dispatch(
            &mut app,
            button,
            WM_SYSKEYDOWN,
            VK_MENU.0 as usize,
            0x20380001,
        );
        dispatch(&mut app, button, WM_SYSKEYDOWN, b'R' as usize, 1 << 29);
        dispatch(&mut app, button, WM_SYSKEYUP, b'R' as usize, 0xe0130001);
        dispatch(
            &mut app,
            button,
            WM_SYSKEYUP,
            VK_MENU.0 as usize,
            0xc0380001,
        );
        for hwnd in [host, panel, button] {
            windows::Win32::UI::Shell::RemoveWindowSubclass(hwnd, Some(watch_menu), 17)
                .ok()
                .unwrap();
        }
        assert!(
            !menu.get(),
            "completed Alt+R opened the system menu before dragging"
        );
        assert!(app.documents[1].state.canvas.borrow().ruler.enabled);
        let xy = |x: isize, y: isize| x | (y << 16);
        dispatch(&mut app, host, WM_LBUTTONDOWN, 1, xy(20, 20));
        dispatch(&mut app, host, WM_MOUSEMOVE, 1, xy(85, 65));
        assert_eq!(GetCapture(), host);
        let reading = app.documents[1]
            .state
            .canvas
            .borrow()
            .ruler
            .segment_size()
            .unwrap();
        assert!(reading[0] > 0 && reading[1] > 0);
        dispatch(&mut app, host, WM_LBUTTONUP, 0, xy(85, 65));
        assert_eq!(
            app.documents[1].state.canvas.borrow().ruler.segment_size(),
            Some(reading)
        );
        assert_eq!(rect(), initial);
        dispatch(&mut app, host, WM_KEYDOWN, 27, 0);
        assert!(!app.documents[1].state.canvas.borrow().ruler.enabled);
        let mut keys = [0; 256];
        keys[VK_MENU.0 as usize] = 0x80;
        for focus in [host, button] {
            let _ = SetFocus(Some(focus));
            SetKeyboardState(&keys).unwrap();
            dispatch(&mut app, focus, WM_KEYDOWN, b'R' as usize, 0x00130001);
            SetKeyboardState(&[0; 256]).unwrap();
            assert!(
                app.documents[1].state.canvas.borrow().ruler.enabled,
                "focused R with queue Alt discarded"
            );
            dispatch(&mut app, host, WM_KEYDOWN, 27, 0);
            assert!(!app.documents[1].state.canvas.borrow().ruler.enabled);
        }
        // Simulate only this private UI thread's queue, never global input.
        SetActiveWindow(host).unwrap();
        let _ = SetFocus(None);
        assert!(GetFocus().is_invalid());
        SetKeyboardState(&keys).unwrap();
        dispatch(&mut app, host, WM_SYSKEYDOWN, b'R' as usize, 0);
        SetKeyboardState(&[0; 256]).unwrap();
        assert!(app.documents[1].state.canvas.borrow().ruler.enabled);
        // The normal release pins without opening the editing strip. Start
        // from that state too, not just the explicit "capture and edit" path.
        app.add_prepared(vec![prepared(true)], true).unwrap();
        let doc = &app.documents[2];
        let ordinary = doc.window.0;
        let strip = doc.panel.0;
        assert!(!IsWindowVisible(strip).as_bool());
        crate::desktop::extension_overlay::sync(ordinary, &doc.state).unwrap();
        assert!(doc.state.canvas.borrow().extension_views.is_some());
        let _ = SetFocus(Some(ordinary));
        dispatch(&mut app, ordinary, WM_SYSKEYDOWN, b'R' as usize, 1 << 29);
        dispatch(&mut app, ordinary, WM_LBUTTONDOWN, 1, xy(20, 20));
        dispatch(&mut app, ordinary, WM_MOUSEMOVE, 1, xy(85, 65));
        assert_eq!(GetCapture(), ordinary);
        dispatch(&mut app, ordinary, WM_LBUTTONUP, 0, xy(85, 65));
        assert!(app.documents[2]
            .state
            .canvas
            .borrow()
            .ruler
            .segment_size()
            .is_some());
        dispatch(&mut app, ordinary, WM_KEYDOWN, 27, 0);
        dispatch(&mut app, ordinary, WM_KEYDOWN, VK_F4.0 as usize, 0);
        assert!(IsWindowVisible(strip).as_bool());
        let ruler =
            GetDlgItem(Some(strip), crate::desktop::pixel_ruler_hud::TOGGLE as i32).unwrap();
        SendMessageW(ruler, BM_CLICK, None, None);
        let mut action = MSG::default();
        let id = crate::desktop::tool_panel::EXECUTE;
        assert!(PeekMessageW(&mut action, Some(ordinary), id, id, PM_REMOVE).as_bool());
        assert_eq!(action.wParam.0, crate::desktop::pixel_ruler_hud::TOGGLE);
        app.dispatch_local_message(&action);
        assert!(app.documents[2].state.canvas.borrow().ruler.enabled);
        dispatch(&mut app, ordinary, WM_LBUTTONDOWN, 1, xy(20, 20));
        dispatch(&mut app, ordinary, WM_MOUSEMOVE, 1, xy(85, 65));
        assert_eq!(GetCapture(), ordinary);
        dispatch(&mut app, ordinary, WM_LBUTTONUP, 0, xy(85, 65));
        let c = app.documents[2].state.canvas.borrow();
        assert!(c.ruler.segment_size().is_some_and(|[x, y]| x > 0 && y > 0));
    })
}
#[test]
fn committed_capture_records_original_size_and_reuse_creates_only_240_thumbnail_without_reentering_history(
) {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let environment = Environment::new();
        let mut app = environment.app();
        let origin = crate::desktop::capture_history_ui::origin(&app.documents[0].state);
        app.add_prepared(vec![prepared(true)], false).unwrap();
        app.capture_history.shutdown();
        {
            let view = app.capture_history.view.borrow();
            assert_eq!(view.data.screenshots.len(), 1);
            assert!(
                view.data.screenshots[0].preview.is_none(),
                "idle history keeps only compact PNG data URLs until the panel opens"
            );
            assert_eq!(
                (
                    view.data.screenshots[0].width,
                    view.data.screenshots[0].height
                ),
                (480, 240)
            );
        }
        app.capture_history.view.borrow_mut().toggle = Some(origin.clone());
        app.process_capture_history(false);
        assert!(app.history_window.is_some());
        let snapshot = app.capture_history.view.borrow().data.clone();
        let entry = &snapshot.screenshots[0];
        assert!(app
            .capture_history
            .view
            .borrow()
            .previews
            .get(entry)
            .is_none());
        app.capture_history.shutdown(); // Settle the panel's background slot; do not decode on the UI thread.
        let preview = app
            .capture_history
            .view
            .borrow()
            .previews
            .get(entry)
            .unwrap()
            .clone();
        let click = Action::Reuse(entry.key.clone(), preview.image.clone());
        drop(preview);
        app.history_window.take();
        assert!(app
            .capture_history
            .view
            .borrow()
            .previews
            .get(entry)
            .is_none());
        assert!(
            entry.preview.is_none(),
            "a retained save snapshot never pins decoded buffers"
        );
        app.apply_history(&origin, click).unwrap();
        let source = &app.documents[0];
        crate::desktop::open_job::finish(source.window.0, &source.state, true);
        app.pending_windows(false).unwrap();
        assert_eq!(app.documents.len(), 3);
        let last = app.documents.last().unwrap().state.canvas.borrow();
        let image = last.image.as_ref().unwrap();
        assert_eq!((image.width, image.height), (480, 240));
        assert_eq!(&image.pixels[..4], &[10, 20, 30, 255]);
        assert!(last.capture_source().is_none());
        drop(last);
        app.capture_history.shutdown();
        assert_eq!(app.capture_history.view.borrow().data.screenshots.len(), 1);
        app.shutdown();
    });
}
#[test]
fn failed_staging_ordinary_import_and_stale_origin_never_add_history_or_windows() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let environment = Environment::new();
        let mut app = environment.app();
        let last =
            crate::capture_last_region::Last::new([1, 2, 4, 5], vec![[0, 0, 100, 100]]).unwrap();
        let mut capture = prepared(true);
        capture.ordinary_region = Some(last.clone());
        capture.ordinary_capture = true;
        assert!(app
            .add_prepared_with(vec![capture], false, |_, _, _, _| Err(Error::new(
                E_FAIL, "injected"
            )))
            .is_err());
        assert!(app.capture_history.view.borrow().captures.is_empty());
        assert!(app.capture_history.view.borrow().last_region.is_none());
        app.add_prepared(vec![prepared(false)], false).unwrap();
        assert!(app.capture_history.view.borrow().last_region.is_none());
        assert!(app.capture_history.view.borrow().captures.is_empty());
        let view = app.capture_history.view.clone();
        assert!(view.borrow().data.screenshots.is_empty());
        let shot =
            crate::capture_history::image::capture("fixture".into(), &prepared(false).image, 1)
                .unwrap();
        let key = shot.key.clone();
        let preview = shot.preview.as_ref().unwrap().image.clone();
        view.borrow_mut().screenshot(shot);
        let before = view.borrow().data.clone();

        let current = crate::desktop::capture_history_ui::origin(&app.documents[0].state);
        let mut stale = current.clone();
        stale.lifetime = Default::default();
        app.apply_history(&stale, Action::Reuse(key, preview.clone()))
            .unwrap();
        let missing = Action::Reuse(Default::default(), preview);
        let error = app.apply_history(&current, missing).unwrap_err();
        assert_eq!(error.code(), E_FAIL);
        assert_eq!(
            error.message(),
            crate::ui_text::text("app-history-preview-unavailable")
        );
        // Reuse starts asynchronously; counting published windows alone would miss a queued restore.
        assert!(app
            .documents
            .iter()
            .all(|d| d.state.open_job.borrow().is_none() && d.state.new_pin.borrow().is_none()));
        assert!(std::sync::Arc::ptr_eq(&before, &view.borrow().data));
        assert!(view.borrow().captures.is_empty());
        assert_eq!(app.documents.len(), 2);

        // A retired HWND still in the collection must not redirect to the other live document.
        let mut departed = current.clone();
        departed.unit = crate::workspace_id::UnitId::parse("departed").unwrap();
        let window = std::mem::replace(
            &mut app.documents[0].window,
            crate::desktop::Window(HWND::default()),
        );
        let rejected = app.history_source(&current).is_none();
        let fallback = app.history_source(&departed).map(|d| d.window.0);
        app.documents[0].window = window;
        assert!(rejected);
        assert_eq!(fallback, Some(app.documents[1].window.0));
        app.shutdown();
    });
}
#[test]
fn failed_edit_strip_preparation_keeps_the_entire_import_unpublished() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let environment = Environment::new();
        let mut app = environment.app();
        let window_count = app.documents.len();
        let topology = app.workspace.topology_stamp();
        let capture_windows = app.capture_windows.borrow().clone();
        let mut capture = prepared(true);
        capture.edit_on_open = true;
        capture.ordinary_capture = true;
        capture.ordinary_region =
            crate::capture_last_region::Last::new([1, 2, 4, 5], vec![[0, 0, 100, 100]]);
        let mut staged = Vec::new();
        let result = app.add_prepared_with(
            vec![prepared(false), capture],
            true,
            |app, state, show, _| {
                let mut document = app.prepare_window(state, show)?;
                staged.push(document.window.0);
                if staged.len() == 2 {
                    // Retire only the staged strip to make real preparation fail.
                    drop(std::mem::replace(
                        &mut document.panel,
                        crate::desktop::Window(HWND::default()),
                    ));
                }
                Ok(document)
            },
        );
        assert!(result.is_err(), "edit strip preparation should fail");
        assert_eq!(staged.len(), 2);
        assert!(staged
            .into_iter()
            .all(|hwnd| !IsWindow(Some(hwnd)).as_bool()));
        assert_eq!(app.documents.len(), window_count);
        assert!(topology.matches(&app.workspace));
        assert_eq!(*app.capture_windows.borrow(), capture_windows);
        assert!(app.capture_history.view.borrow().captures.is_empty());
        assert!(app.capture_history.view.borrow().last_region.is_none());
        app.shutdown();
    });
}
#[test]
fn visible_capture_starts_in_free_mode_without_opening_the_edit_strip() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let environment = Environment::new();
        let mut app = environment.app();
        app.documents[0]
            .state
            .canvas
            .borrow_mut()
            .select_tool(crate::editor::Tool::Brush);
        app.add_prepared(vec![prepared(true)], true).unwrap();
        let doc = app.documents.last().unwrap();
        assert!(IsWindowVisible(doc.window.0).as_bool());
        assert!(!IsWindowVisible(doc.panel.0).as_bool());
        assert_eq!(doc.state.canvas.borrow().tool, crate::editor::Tool::Pan);
        assert!(doc.state.canvas.borrow().selected_indices().is_empty());
        assert!(neuro_mini_ui::property_window(doc.panel.0).is_none());
        app.add_prepared(vec![prepared(false)], true).unwrap();
        assert!(IsWindowVisible(app.documents.last().unwrap().panel.0).as_bool());
        assert!(!IsWindowVisible(app.documents[1].panel.0).as_bool());
        app.shutdown();
    });
}
#[test]
fn color_reuse_is_nonfatal_on_copy_failure_and_delete_only_removes_the_clicked_entry() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let environment = Environment::new();
        let mut app = environment.app();
        let origin = crate::desktop::capture_history_ui::origin(&app.documents[0].state);
        let color = crate::stroke_style::Color(1, 2, 3);
        let result = app.apply_history_with(
            &origin,
            Action::Color(color, "#010203".into()),
            |_, hex, current| {
                assert_eq!(hex, "#010203");
                assert!(current());
                Err(Error::new(E_FAIL, "injected clipboard failure"))
            },
        );
        assert!(result.is_err());
        assert_eq!(
            app.documents[0]
                .state
                .canvas
                .borrow()
                .editor
                .style()
                .color(),
            color
        );
        app.add_prepared(vec![prepared(true)], false).unwrap();
        app.capture_history.shutdown();
        let view = app.capture_history.view.clone();
        let original_key = view.borrow().data.screenshots[0].key.clone();
        // Even identical ID, timestamp and encoded pixels identify a different capture.
        let mut replacement = view.borrow().data.screenshots[0].clone();
        replacement.key = Default::default();
        let key = replacement.key.clone();
        view.borrow_mut().screenshot(replacement);
        app.apply_history(&origin, Action::Delete(original_key))
            .unwrap();
        assert!(view.borrow().data.by_key(&key).is_some());
        app.apply_history(&origin, Action::Delete(key)).unwrap();
        assert!(view.borrow().data.screenshots.is_empty());
        assert_eq!(app.documents.len(), 2);
        assert_eq!(
            app.documents[1]
                .state
                .canvas
                .borrow()
                .image
                .as_ref()
                .unwrap()
                .width,
            480
        );
        app.shutdown();
    });
}
#[test]
fn open_or_focus_keeps_open_window_alive_while_toggle_closes_it() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let environment = Environment::new();
        let mut app = environment.app();
        crate::desktop::capture_history_ui::open_or_focus(&app.documents[0].state);
        app.process_capture_history(false);
        let first = app
            .history_window
            .as_ref()
            .and_then(|w| w.handle())
            .unwrap();
        let _ = ShowWindow(first, SW_SHOWNOACTIVATE);
        crate::desktop::capture_history_ui::open_or_focus(&app.documents[0].state);
        app.process_capture_history(false);
        assert_eq!(
            app.history_window.as_ref().and_then(|w| w.handle()),
            Some(first)
        );
        crate::desktop::capture_history_ui::toggle(&app.documents[0].state);
        app.process_capture_history(false);
        assert!(app.history_window.is_none());
        app.shutdown();
    });
}
