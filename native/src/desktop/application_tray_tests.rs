//! Main-loop continuation for resident icons; hidden Application with injected notifications, without operating the system tray.
use super::*;
use crate::desktop::{tray, Apartment};
use std::cell::Cell;

unsafe fn app() -> Application {
    let instance = crate::desktop::workspace_window_fixture::register();
    let document =
        DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
    Application::new(instance, document)
}

#[test]
fn tray_clear_pins_closes_visible_hidden_and_locked_documents_and_keeps_resident() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut app = app();
        let image = desktop::image::Image::from_encoded(smoke::image_fixture::PNG).unwrap();
        for _ in 0..2 {
            app.add_state(State::new(Some(image.clone()), true).unwrap(), false)
                .unwrap();
        }
        app.add_state(State::new(Some(image), false).unwrap(), false)
            .unwrap();
        let unpinned = app.documents[3].window.0;
        let resident = app.documents[0].window.0;
        app.ensure_tray_with(|doc| tray::start_with(&doc.state, || Ok(())));
        let visible = &app.documents[1];
        let hidden = &app.documents[2];
        visible.show_content(SW_SHOWNOACTIVATE);
        hidden.state.group_hidden.set(true);
        hidden.state.group_locked.set(true);
        assert!(IsWindowVisible(visible.window.0).as_bool());
        assert!(!IsWindowVisible(hidden.window.0).as_bool());
        let closing =
            [visible, hidden].map(|doc| (doc.window.0, doc.panel.0, doc.state.unit_id.clone()));
        let history = app.capture_history.view.clone();
        let source = app.restored_session.as_ref().unwrap().original.clone();
        hidden.state.file_dialog.set(true);
        assert!(
            tray::actions::execute(hidden.window.0, &hidden.state, tray::actions::CLEAR_PINS)
                .unwrap()
        );
        assert_eq!(app.documents.len(), 4, "callback must defer closure");
        assert!(app.process_clear_pins());
        for (hwnd, panel, unit) in closing {
            assert!(!IsWindow(Some(hwnd)).as_bool());
            assert!(!IsWindow(Some(panel)).as_bool());
            assert!(!app.workspace.contains(&unit));
        }
        assert_eq!(app.documents.len(), 2);
        assert_eq!(app.documents[0].window.0, resident);
        assert!(tray::is_resident(&app.documents[0].state));
        assert_eq!(app.documents[1].window.0, unpinned);
        assert!(app.documents[1].is_alive());
        assert!(std::rc::Rc::ptr_eq(&history, &app.capture_history.view));
        assert!(app
            .restored_session
            .as_ref()
            .unwrap()
            .original
            .same_storage(&source));
        assert!(tray::actions::execute(
            resident,
            &app.documents[0].state,
            tray::actions::CLEAR_PINS
        )
        .unwrap());
        assert!(app.process_clear_pins());
        assert!(!app.process_clear_pins());
        assert!(IsWindow(Some(resident)).as_bool());
    });
}

#[test]
fn tray_clear_pins_recreates_the_resident_when_the_tray_owner_is_a_pin() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut app = app();
        let doc = &app.documents[0];
        doc.state.canvas.borrow_mut().pinned = true;
        let unit = doc.state.unit_id.clone();
        assert!(
            tray::actions::execute(doc.window.0, &doc.state, tray::actions::CLEAR_PINS).unwrap()
        );
        assert!(app.process_clear_pins());
        assert!(app.documents.is_empty());
        let mut quit = MSG::default();
        // Drain posted wakeups before Win32 generates the low-priority quit message.
        for _ in 0..64 {
            assert!(PeekMessageW(&mut quit, None, 0, 0, PM_REMOVE).as_bool());
            if quit.message == WM_QUIT {
                break;
            }
            DispatchMessageW(&quit);
        }
        assert_eq!(quit.message, WM_QUIT);
        assert_eq!(quit.wParam.0, 0);
        app.resume_empty_with(|doc| tray::start_with(&doc.state, || Ok(())))
            .unwrap();
        assert!(!app.workspace.contains(&unit));
        let host = &app.documents[0];
        assert!(host.is_alive() && tray::is_resident(&host.state));
        let canvas = host.state.canvas.borrow();
        assert!(!canvas.pinned && canvas.image.is_none());
        assert!(!IsWindowVisible(host.window.0).as_bool());
    }
}

#[test]
fn clipboard_cascade_and_current_target_reach_real_staged_windows() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut app = app();
        crate::desktop::application::paste_smoke::run(&mut app).unwrap();
        // Visible paste already created auxiliary windows; later failed imports must still roll back completely.
        assert!(app.capture_windows.borrow().len() > app.documents.len() * 2);
        crate::desktop::application::drop_smoke::run(&mut app).unwrap();
    }
}

#[test]
fn visible_paste_preserves_whole_application_smoke_lifecycle() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let instance = crate::desktop::workspace_window_fixture::register();
        smoke::run(instance, Default::default()).unwrap();
    }
}

#[test]
#[ignore = "requires a freshly created noninteractive window station with an isolated clipboard"]
fn clipboard_system_publication_preserves_source_cascade() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut app = app();
        crate::desktop::application::paste_smoke::system::run(&mut app).unwrap();
    }
}

#[test]
fn external_paste_position_does_not_change_initial_scale() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut app = app();
        let mut pin = crate::desktop::open_image::PreparedDocument::from_image(
            crate::desktop::image::Image {
                width: 2400,
                height: 1600,
                pixels: vec![255; 2400 * 1600 * 4].into(),
            },
            true,
        )
        .unwrap();
        pin.paste_origin = Some(POINT { x: -1000, y: 100 });
        app.add_prepared(vec![pin], false).unwrap();
        let mut rect = RECT::default();
        GetWindowRect(app.documents.last().unwrap().window.0, &mut rect).unwrap();
        assert_eq!(
            (
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top
            ),
            (-1000, 100, 1200, 800)
        );
    }
}

#[test]
fn pasted_pins_start_idle_without_changing_source_toolbar_and_can_be_edited_explicitly() {
    use crate::desktop::{open_image::PreparedDocument, open_job, paste_input};
    use crate::editor::Tool;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_F4;
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut app = app();
        let fixture = smoke::image_fixture::ImageFile::new().unwrap();
        app.add_prepared(
            vec![PreparedDocument::open(fixture.path(), true).unwrap()],
            true,
        )
        .unwrap();
        let source_index = app.documents.len() - 1;
        let source = &app.documents[source_index];
        // Ordinary image opens retain automatic-display rules; keep only newly pasted windows collapsed.
        assert!(IsWindowVisible(source.panel.0).as_bool());
        SendMessageW(source.panel.0, WM_CLOSE, None, None);
        let key = |hwnd| SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_F4.0 as usize)), None);
        for (source_open, source_tool) in [(true, Tool::Brush), (false, Tool::Pan)] {
            let source = &app.documents[source_index];
            key(source.window.0);
            source.state.canvas.borrow_mut().select_tool(source_tool);
            let stamp = source.state.canvas.borrow().editor.document_stamp();
            paste_input::deliver_at(
                source.window.0,
                &source.state,
                paste_input::Snapshot::Files(vec![fixture.path().to_owned()]),
                true,
                POINT { x: 200, y: 200 },
            )
            .unwrap();
            open_job::finish(source.window.0, &source.state, true);
            app.pending_windows(true).unwrap();
            let pin = app.documents.last().unwrap();
            paste_smoke::verify_idle(pin).unwrap();
            key(pin.window.0);
            assert!(IsWindowVisible(pin.panel.0).as_bool());
            assert_eq!(pin.state.canvas.borrow().tool, Tool::Select);
            key(pin.window.0);
            paste_smoke::verify_idle(pin).unwrap();
            let source = &app.documents[source_index];
            assert_eq!(IsWindowVisible(source.panel.0).as_bool(), source_open);
            assert_eq!(source.state.canvas.borrow().tool, source_tool);
            assert!(stamp.matches(&source.state.canvas.borrow().editor));
        }
    }
}

#[test]
fn startup_presentation_keeps_empty_host_hidden_but_shows_actual_documents() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let app = app();
        let doc = &app.documents[0];
        doc.show_content(SW_SHOWNORMAL);
        assert!(!IsWindowVisible(doc.window.0).as_bool());
        assert!(!IsWindowVisible(doc.panel.0).as_bool());
        app.ensure_tray_with(|doc| tray::start_with(&doc.state, || Ok(())));
        assert!(tray::is_resident(&doc.state));
        doc.state.canvas.borrow_mut().pinned = true;
        doc.show_content(SW_SHOWNOACTIVATE);
        assert!(IsWindowVisible(doc.window.0).as_bool());
        assert!(!IsWindowVisible(doc.panel.0).as_bool());
        let _ = ShowWindow(doc.window.0, SW_HIDE);
        doc.state.group_hidden.set(true);
        doc.show_content(SW_SHOWNORMAL);
        assert!(!IsWindowVisible(doc.window.0).as_bool());
    }
}

#[test]
fn initial_loop_installs_one_resident_and_closed_owner_transfers_to_a_live_document() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut app = app();
        let calls = std::cell::RefCell::new(Vec::new());
        let install = |doc: &DocumentWindow| {
            calls.borrow_mut().push(doc.window.0);
            tray::start_with(&doc.state, || Ok(()))
        };
        let first = app.documents[0].window.0;
        assert!(!tray::is_resident(&app.documents[0].state));
        app.ensure_tray_with(install);
        assert!(tray::is_resident(&app.documents[0].state));
        assert!(!tray::is_hidden(&app.documents[0].state));
        app.ensure_tray_with(install);
        app.add_window(false).unwrap();
        app.ensure_tray_with(install);
        assert_eq!(*calls.borrow(), [first]);
        let second = app.documents[1].window.0;
        DestroyWindow(first).unwrap();
        // Even before collect_closed releases old State, a destroyed resident must not count as usable.
        app.ensure_tray_with(install);
        app.collect_closed();
        app.ensure_tray_with(install);
        assert_eq!(*calls.borrow(), [first, second]);
        assert!(tray::is_resident(&app.documents[0].state));
    }
}

#[test]
fn whole_owner_replacement_reinstalls_once_without_requiring_a_hide_action() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut app = app();
        app.ensure_tray_with(|doc| tray::start_with(&doc.state, || Ok(())));
        let previous = app.documents[0].window.0;
        let next = app
            .prepare_window(State::new(None, false).unwrap(), false)
            .unwrap();
        let current = next.window.0;
        let previous = (previous, std::mem::replace(&mut app.documents[0], next));
        drop(previous.1);
        assert!(!IsWindow(Some(previous.0)).as_bool());
        let calls = Cell::new(0);
        app.ensure_tray_with(|doc| {
            assert_eq!(doc.window.0, current);
            calls.set(calls.get() + 1);
            tray::start_with(&doc.state, || Ok(()))
        });
        app.ensure_tray_with(|_| panic!("Replacement must not duplicate resident icons"));
        assert_eq!(calls.get(), 1);
    }
}

#[test]
fn unavailable_shell_is_not_retried_on_every_loop_or_hidden_as_a_side_effect() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let app = app();
        let hwnd = app.documents[0].window.0;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        app.ensure_tray_with(|doc| {
            tray::start_with(&doc.state, || {
                Err(Error::new(E_FAIL, "Injected unavailable Shell"))
            })
        });
        app.ensure_tray_with(|_| panic!("No unbounded loop retry"));
        assert!(IsWindowVisible(hwnd).as_bool());
        assert!(!tray::is_hidden(&app.documents[0].state));
    }
}

#[test]
fn unavailable_shell_preserves_commands_on_new_or_recreated_empty_host() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        for recreate in [false, true] {
            for global_key in [false, true] {
                let mut app = app();
                let initial = app.documents[0].state.unit_id.clone();
                let attempts = Cell::new(0);
                let install = |doc: &DocumentWindow| {
                    attempts.set(attempts.get() + 1);
                    assert!(!IsWindowVisible(doc.window.0).as_bool());
                    // Simulate registration results; fixtures occupy neither global machine shortcuts nor Shell icons.
                    doc.state.global_capture.set(global_key);
                    tray::start_with(&doc.state, || {
                        Err(Error::new(E_FAIL, "Injected unavailable Shell"))
                    })
                };
                if recreate {
                    DestroyWindow(app.documents[0].window.0).unwrap();
                    app.resume_empty_with(install).unwrap();
                    assert!(!app.workspace.contains(&initial));
                } else {
                    app.ensure_tray_with(install);
                }
                let doc = &app.documents[0];
                doc.state.global_capture.set(false);
                assert!(doc.is_alive() && tray::is_resident(&doc.state));
                assert_eq!(IsWindowVisible(doc.window.0).as_bool(), !global_key);
                assert_eq!(IsWindowVisible(doc.panel.0).as_bool(), !global_key);
                assert!(!tray::is_hidden(&doc.state));
                if !global_key {
                    let button =
                        GetDlgItem(Some(doc.panel.0), desktop::capture_input::DEFAULT as i32)
                            .unwrap();
                    assert!(IsWindowVisible(button).as_bool());
                    assert!(
                        windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(button)
                            .as_bool()
                    );
                    SendMessageW(
                        doc.window.0,
                        WM_SYSCOMMAND,
                        Some(WPARAM(SC_CLOSE as usize)),
                        None,
                    );
                    assert!(doc.is_alive() && doc.state.exit_requested.replace(false));
                }
                app.ensure_tray_with(|_| panic!("failed Shell install must not retry per message"));
                assert_eq!(attempts.get(), 1);
                if !global_key {
                    let fallback = app.documents[0].window.0;
                    app.add_window(false).unwrap();
                    SendMessageW(
                        fallback,
                        WM_SYSCOMMAND,
                        Some(WPARAM(SC_CLOSE as usize)),
                        None,
                    );
                    assert!(!app.documents[0].is_alive() && app.documents[1].is_alive());
                    assert!(!app.documents[0].state.exit_requested.get());
                }
            }
        }
    }
}

#[test]
fn deleting_last_pin_recreates_hidden_transient_host_but_explicit_exit_does_not() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut app = app();
        let old_unit = app.documents[0].state.unit_id.clone();
        DestroyWindow(app.documents[0].window.0).unwrap();
        app.resume_empty_with(|doc| tray::start_with(&doc.state, || Ok(())))
            .unwrap();
        assert_eq!(app.documents.len(), 1);
        let doc = &app.documents[0];
        assert!(doc.is_alive() && tray::is_resident(&doc.state));
        assert!(!IsWindowVisible(doc.window.0).as_bool());
        assert!(!IsWindowVisible(doc.panel.0).as_bool());
        assert!(doc.state.canvas.borrow().image.is_none());
        assert!(!app.workspace.contains(&old_unit));
        assert_eq!(
            app.restored_session
                .as_ref()
                .unwrap()
                .transient_host
                .as_ref(),
            Some(&doc.state.unit_id)
        );
        app.resume_empty_with(|_| panic!("must not create another resident"))
            .unwrap();
        app.exit_committed = true;
        DestroyWindow(app.documents[0].window.0).unwrap();
        app.resume_empty_with(|_| panic!("explicit exit must not restart"))
            .unwrap();
        assert!(app.documents.is_empty());
    }
}
