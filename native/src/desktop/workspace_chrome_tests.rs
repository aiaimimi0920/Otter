//! Owned HWNDs/original Application transactions; no hotkey registration, foreground changes, or physical-input injection.
use super::*;
pub(in crate::desktop::application) unsafe fn app() -> Application {
    let instance = crate::desktop::workspace_window_fixture::register();
    Application::new(
        instance,
        DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap(),
    )
}
pub(in crate::desktop) unsafe fn catalog() -> Rc<Catalog> {
    let app = app();
    Catalog::capture(&app.documents, &app.live_sessions, &app.workspace)
}
/// Real host bindings and selection owner; the caller owns the isolated desktop.
pub(in crate::desktop) unsafe fn with_selected_pins(
    order: &[usize],
    test: impl FnOnce(&[DocumentWindow]),
) {
    let mut app = app();
    for index in 0..order.len() {
        let image = desktop::image::Image {
            width: 2,
            height: 2,
            pixels: [index as u8 + 1, 80, 120, 255].repeat(4).into(),
        };
        let mut state = State::new(Some(image), true).unwrap();
        state.frame_name = Some(format!("selected-{index}"));
        let doc = app
            .prepare_window_at(
                state,
                false,
                crate::pin_geometry::PinRect {
                    x: 80 + index as i32 * 4,
                    y: 70,
                    width: 60,
                    height: 60,
                },
            )
            .unwrap();
        app.workspace
            .add_units([doc.state.unit_id.clone()])
            .unwrap();
        doc.show_content(SW_SHOWNOACTIVATE);
        app.documents.push(doc);
    }
    app.sync_workspace_chrome(true);
    for &index in order {
        app.chrome
            .select_for_test(app.documents[index + 1].window.0);
    }
    test(&app.documents[1..]);
    app.shutdown();
}
#[cfg(any(not(feature = "scoped-tests"), feature = "test-canvas"))]
#[path = "workspace_chrome_window_tests.rs"]
mod window_tests;
#[path = "workspace_chrome_wipe_tests.rs"]
pub(in crate::desktop) mod wipe;
#[test]
fn hidden_runtime_does_not_create_any_chrome_or_retain_application_through_a_cycle() {
    unsafe {
        let mut app = app();
        let binding = app.chrome.bind();
        app.sync_workspace_chrome(false);
        assert!(app.chrome.windows.is_none());
        assert!(app.chrome.idle());
        drop(app);
        assert!(binding.upgrade().is_none());
    }
}
#[test]
fn shared_link_commit_rejects_cycle_and_stale_catalog_without_deleting_old_edge() {
    unsafe {
        let mut app = app();
        app.add_window(false).unwrap();
        let catalog = Catalog::capture(&app.documents, &app.live_sessions, &app.workspace);
        let link = catalog.make_link(0, 1, 0, 0).unwrap().unwrap();
        app.apply_link_creation(desktop::link_catalog::Creation {
            catalog: catalog.clone(),
            link,
        });
        assert_eq!(app.workspace.links().len(), 1);
        let original = app.workspace.links()[0].clone();
        let stale = catalog.make_link(1, 0, 0, 0).unwrap().unwrap();
        app.apply_link_creation(desktop::link_catalog::Creation {
            catalog,
            link: stale,
        });
        assert_eq!(app.workspace.links(), std::slice::from_ref(&original));
        let fresh = Catalog::capture(&app.documents, &app.live_sessions, &app.workspace);
        let cycle = fresh.make_link(1, 0, 0, 0).unwrap().unwrap();
        app.apply_link_creation(desktop::link_catalog::Creation {
            catalog: fresh,
            link: cycle,
        });
        assert_eq!(app.workspace.links(), [original]);
        app.shutdown();
    }
}
#[test]
fn document_link_queue_consumes_request_without_connecting_locked_target() {
    unsafe {
        let mut app = app();
        app.add_window(false).unwrap();
        let catalog = Catalog::capture(&app.documents, &app.live_sessions, &app.workspace);
        let link = catalog.make_link(0, 1, 0, 0).unwrap().unwrap();
        app.documents[1].state.group_locked.set(true);
        // Workspace group lock normally updates both owners; the direct State flag is also authoritative.
        *app.documents[1].state.link_creation.borrow_mut() =
            Some(desktop::link_catalog::Creation { catalog, link });
        app.pending_link_changes();
        assert!(app.documents[1].state.link_creation.borrow().is_none());
        assert!(app.workspace.links().is_empty());
        app.shutdown();
    }
}
#[test]
fn chrome_link_admission_rechecks_locked_source_and_hidden_target() {
    unsafe {
        let mut app = app();
        app.add_window(false).unwrap();
        let catalog = Catalog::capture(&app.documents, &app.live_sessions, &app.workspace);
        let link = catalog.make_link(0, 1, 0, 0).unwrap().unwrap();
        for (locked, hidden) in [(true, false), (false, true), (false, false)] {
            app.documents[0].state.group_locked.set(locked);
            app.documents[1].state.group_hidden.set(hidden);
            app.apply_link_creation(desktop::link_catalog::Creation {
                catalog: catalog.clone(),
                link: link.clone(),
            });
            let expected = if locked || hidden {
                &[]
            } else {
                std::slice::from_ref(&link)
            };
            assert_eq!(
                app.workspace.links(),
                expected,
                "locked={locked}, hidden={hidden}"
            );
        }
        app.shutdown();
    }
}
#[test]
fn clean_mode_controls_bound_live_but_does_not_change_an_independent_host() {
    let owner = Owner::default();
    let binding = RefCell::new(owner.bind());
    for (mode, visible) in [(Mode::All, true), (Mode::Border, true), (Mode::None, false)] {
        owner.ui.mode.set(mode);
        assert_eq!(live_frame(&binding), visible);
    }
    drop(owner);
    assert!(live_frame(&binding));
}
#[test]
fn same_error_is_not_queued_again_after_reporting() {
    let ui = Ui::default();
    ui.fail(Error::from(E_OUTOFMEMORY));
    assert_eq!(
        ui.failure.borrow_mut().take().unwrap().code(),
        E_OUTOFMEMORY
    );
    ui.reported.set(Some(E_OUTOFMEMORY));
    ui.fail(Error::from(E_OUTOFMEMORY));
    assert!(ui.failure.borrow().is_none());
    ui.fail(Error::from(E_ABORT));
    assert_eq!(ui.failure.borrow().as_ref().unwrap().code(), E_ABORT);
}
