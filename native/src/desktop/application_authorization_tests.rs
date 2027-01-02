//! Real application owners, thread handles, and shared window state; a missing isolated test profile creates neither an identity nor HTTP traffic.
use super::*;
use crate::desktop::{document_window::DocumentWindow, Apartment};
use std::{os::windows::io::AsRawHandle, path::PathBuf};
use windows::Win32::System::{LibraryLoader::GetModuleHandleW, Threading::WaitForSingleObject};
#[path = "application_projection_inbox_tests.rs"]
mod projection_inbox;
#[path = "application_projection_policy_ui_tests.rs"]
mod projection_policy;

unsafe fn application() -> Application {
    let instance = crate::desktop::workspace_window_fixture::register();
    let document =
        DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
    Application::new(instance, document)
}
fn task(root: &std::path::Path) -> Task {
    Task::Configured {
        config: Config::new("https://127.0.0.1:1", root, "Authorization test").unwrap(),
        action: Action::Renew,
    }
}
fn missing_profile() -> PathBuf {
    let root = crate::test_temp_root().join(format!(
        "otter-auth-ui-missing-{:?}",
        unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap()
    ));
    assert!(!root.exists());
    root
}
fn elevated_runner_token() -> bool {
    match crate::bounded_worker_process::require_ordinary_token() {
        Ok(()) => false,
        Err(error)
            if error.kind() == std::io::ErrorKind::PermissionDenied
                && error
                    .to_string()
                    .contains("(stage=WorkerPermissions, category=Elevated)") =>
        {
            true
        }
        Err(error) => panic!("unexpected token rejection: kind={:?}", error.kind()),
    }
}
#[test]
fn completed_worker_updates_shared_status_without_creating_identity_or_retaining_handle() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let mut app = application();
        let state = app.bind_window_state(State::new(None, false).unwrap());
        assert!(std::rc::Rc::ptr_eq(
            &state.authorization,
            &app.authorization
        ));
        let root = missing_profile();
        app.authorization.borrow_mut().origin = Some("https://127.0.0.1:1".into());
        app.authorization.borrow_mut().busy = true;
        app.authorization_owner.start(task(&root)).unwrap();
        {
            let handle = app.authorization_owner.wait_handles().next().unwrap();
            assert_eq!(
                WaitForSingleObject(HANDLE(handle.as_raw_handle()), 5000),
                WAIT_OBJECT_0
            );
        }
        if elevated_runner_token() {
            // The production entry point must not publish a completed worker on
            // an elevated token; exercise that boundary before
            // polling the same owner through the existing test-only seam.
            assert!(!crate::elevation_status::allows_desktop_integrations());
            state.authorization.borrow_mut().request =
                Some(Request::Select("https://blocked.example".into()));
            app.process_authorization();
            assert!(state.authorization.borrow().request.is_none());
            assert_eq!(
                state.authorization.borrow().origin.as_deref(),
                Some("https://127.0.0.1:1")
            );
            assert!(state.authorization.borrow().busy);
            assert_eq!(app.authorization_owner.wait_handles().count(), 1);
            app.process_authorization_with_projection(Config::from_env);
        } else {
            assert!(crate::elevation_status::allows_desktop_integrations());
            app.process_authorization();
        }
        assert!(!state.authorization.borrow().busy);
        assert_eq!(
            state.authorization.borrow().status,
            crate::ui_text::format(
                "app-authorization-failed",
                &[("error", "Store(Missing)".into())]
            )
        );
        assert!(app.authorization_owner.finished());
        assert_eq!(app.authorization_owner.wait_handles().count(), 0);
        assert!(!root.exists());
        app.shutdown();
        assert!(state.authorization.borrow().closed);
    }
}
#[test]
fn selection_discards_old_completion_and_shutdown_clears_queued_request_and_reaps_task() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let mut app = application();
        let root = missing_profile();
        app.authorization.borrow_mut().origin = Some("https://127.0.0.1:1".into());
        app.authorization_owner.start(task(&root)).unwrap();
        app.authorization.borrow_mut().request =
            Some(Request::Select("https://selected.example".into()));
        app.process_authorization_with_projection(Config::from_env);
        assert_eq!(
            app.authorization.borrow().status,
            crate::ui_text::text("app-service-selected-no-session")
        );
        app.authorization_owner.start(task(&root)).unwrap();
        app.authorization.borrow_mut().request = Some(Request::Start(Action::RequestPairing));
        app.shutdown();
        assert!(app.authorization_owner.finished());
        assert!(app.authorization.borrow().request.is_none());
        assert!(app.authorization.borrow().closed);
        assert!(!root.exists());
    }
}

#[test]
fn discovery_requires_live_authorization_and_service_changes_clear_catalog() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let mut app = application();
        let origin = "https://127.0.0.1:1";
        app.authorization.borrow_mut().origin = Some(origin.into());
        app.authorization.borrow_mut().request = Some(Request::Discover);
        app.process_authorization_with_projection(Config::from_env);
        assert!(!app.remote_sessions.discovering());
        assert!(!app.authorization.borrow().catalog_busy);
        assert_eq!(
            app.authorization.borrow().status,
            crate::ui_text::format(
                "app-authorization-required-detail",
                &[("error", "Credential".into())]
            )
        );
        for request in [
            Request::Cancel,
            Request::Select("https://changed.example".into()),
        ] {
            let mut view = app.authorization.borrow_mut();
            view.catalog = Some(crate::live_relay_catalog_runtime::Catalog {
                origin: origin.into(),
                device_id: "device".into(),
                entries: Vec::new(),
            });
            view.catalog_busy = true;
            view.request = Some(request);
            drop(view);
            app.process_authorization_with_projection(Config::from_env);
            assert!(app.authorization.borrow().catalog.is_none());
            assert!(!app.authorization.borrow().catalog_busy);
        }
        // Background lease revocation may normally return Stopped; never leave the UI permanently busy.
        app.authorization.borrow_mut().catalog_busy = true;
        app.poll_remote_live(false).unwrap();
        assert!(!app.authorization.borrow().catalog_busy);
        app.shutdown();
        assert!(app.authorization.borrow().catalog.is_none());
    }
}

#[test]
fn cancellation_preserves_stop_failure_by_state_not_translated_text() {
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let mut app = application();
        for failed in [true, false] {
            {
                let mut view = app.authorization.borrow_mut();
                view.origin = Some("https://selected.example".into());
                view.request = Some(Request::Cancel);
                view.status = "opaque stop failure".into();
            }
            app.process_authorization_with_projection_status(
                &mut |_| panic!("untrusted cancellation must not prepare a client"),
                failed,
            );
            assert!(app.authorization.borrow().request.is_none());
            assert_eq!(
                app.authorization.borrow().status,
                if failed {
                    "opaque stop failure"
                } else {
                    crate::ui_text::text("app-session-cleared")
                }
            );
        }
        app.shutdown();
    }
}

#[test]
fn headless_remote_poll_reports_all_completed_viewers_and_settles_surface_status() {
    use crate::{
        desktop::composition::relay::session::Session,
        device_authorization_lease::Grant,
        device_session_client::tests::session,
        live_relay_control_runtime::{Runtime, Target},
    };
    let _apartment = Apartment::new().unwrap();
    unsafe {
        let mut app = application();
        let profile = std::env::temp_dir();
        let origins = ["https://127.0.0.1:1", "https://127.0.0.1:2"];
        for origin in origins {
            // A valid test record that is guaranteed expired under the actual wall clock; the thread touches neither files nor the network.
            let mut grant = Grant::new(session(origin, 1));
            let runtime = Runtime::start_configured(
                Config::new(origin, &profile, "Remote settlement test").unwrap(),
                grant.lease(origin, 0).unwrap(),
                Target {
                    session: "live:test".into(),
                    surface: "surface:test".into(),
                    attachment: "attach:test".into(),
                    expected: None,
                    selected: None,
                },
                |_| panic!("expired fixture must not reach the consumer"),
            )
            .unwrap();
            let handle = runtime.wait_handle().unwrap();
            assert_eq!(
                WaitForSingleObject(HANDLE(handle.as_raw_handle()), 5000),
                windows::Win32::Foundation::WAIT_OBJECT_0
            );
            app.remote_sessions
                .insert_for_test(origin.into(), Session::from_runtime(runtime));
        }
        {
            let mut view = app.authorization.borrow_mut();
            view.mount_busy = true;
            view.restoring = true;
            view.recovery_status = "pend".into();
        }
        let error = app.poll_remote_live(false).unwrap_err();
        assert_eq!(error.code(), E_FAIL);
        let message = error.to_string();
        for origin in origins {
            assert!(message.contains(origin), "{message}");
        }
        assert_eq!(
            message.matches("Preparation(Credential)").count(),
            2,
            "{message}"
        );
        let view = app.authorization.borrow();
        assert!(!view.mount_busy && !view.restoring && view.recovery_status.is_empty());
        assert!(view.live.watching.is_empty());
        drop(view);
        assert_eq!(app.remote_sessions.wait_handles().count(), 0);
        app.poll_remote_live(false).unwrap();
        app.shutdown();
    }
}
