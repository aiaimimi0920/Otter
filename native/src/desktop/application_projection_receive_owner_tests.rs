//! Real authorization/TLS -> sole production owner -> hidden append/checkpoint, with cancellation/source/revocation/failure/exit protection.
use super::*;
use crate::desktop::application::projection;
#[path = "application_projection_abandonment_tests.rs"]
mod abandonment;
#[path = "application_projection_display_recovery_tests.rs"]
mod display_recovery;
#[path = "application_projection_receive_owner_fixture.rs"]
mod fixture;
#[path = "application_projection_receive_lifecycle_tests.rs"]
mod lifecycle;
#[path = "application_projection_policy_lifecycle_tests.rs"]
mod policy_lifecycle;
#[path = "application_projection_poll_tests.rs"]
mod poll;
#[path = "application_projection_reattach_tests.rs"]
mod reattach;
#[path = "application_projection_visible_tests.rs"]
mod visible;
use fixture::{checkpoint, until, Fixture};

unsafe fn checkpoint_conflict(fixture: &mut Fixture) {
    let received_pixels = |fixture: &Fixture| {
        let doc = fixture
            .app
            .documents
            .iter()
            .find(|doc| doc.state.unit_id.as_str() == fixture.ticket().unit())
            .expect("received unit must retain its document");
        assert!(doc.is_alive());
        assert!(!IsWindowVisible(doc.window.0).as_bool());
        let canvas = doc.state.canvas.borrow();
        canvas.image.as_ref().unwrap().pixels.clone()
    };
    let before = received_pixels(fixture);
    let path = fixture.files.root().join("workspace.json");
    std::fs::write(&path, b"competing checkpoint").unwrap();
    let poll = |fixture: &mut Fixture| {
        fixture.app.pending_workspace_save_with(|_, _, message, _| {
            panic!("background checkpoint must not notify the UI: {message}")
        });
    };
    let end = Instant::now() + Duration::from_secs(10);
    while !fixture.app.checkpoint_writes_stopped() {
        assert!(Instant::now() < end, "checkpoint did not stop on conflict");
        poll(fixture);
        std::thread::yield_now();
    }
    poll(fixture);
    assert!(fixture.app.save_job.is_none());
    assert!(!fixture.app.checkpoint_pending());
    fixture.app.process_authorization_with_projection(|_| {
        panic!("failed checkpoint must not request a displayed receipt")
    });
    assert!(!fixture.app.projection_receive.busy());
    assert_eq!(
        fixture.app.authorization.borrow().projection.status,
        crate::ui_text::text("app-projection-reception-incomplete")
    );
    assert!(fixture
        .app
        .projection_checkpoint_inclusion(fixture.ticket())
        .is_none());
    assert!(fixture.unit_present());
    assert!(received_pixels(fixture).same_storage(&before));
    assert_eq!(std::fs::read(path).unwrap(), b"competing checkpoint");
}

unsafe fn run(case: u8) {
    run_routed(case, false)
}
unsafe fn run_routed(case: u8, offline: bool) {
    let _serial = crate::loom_bridge_client::tests::execution_job::SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _com = Apartment::new().unwrap();
    let mut fixture = if offline {
        Fixture::offline(false)
    } else {
        Fixture::new()
    };
    if case == 9 {
        fixture
            .app
            .restored_session
            .as_mut()
            .unwrap()
            .edit_original(b"invalid append source".to_vec().into());
    }
    let ready = fixture.accepted(case == 0);
    let journal = fixture.journal();
    if case == 1 {
        let source = fixture
            .app
            .restored_session
            .as_ref()
            .unwrap()
            .original
            .to_vec();
        fixture
            .app
            .restored_session
            .as_mut()
            .unwrap()
            .edit_original(source.into());
    }
    if let Some(ready) = ready {
        fixture.app.receive_projection_ready(ready);
    }
    if case == 1 {
        assert!(!fixture.app.projection_receive.busy());
        assert!(!fixture.unit_present());
    } else if case == 2 {
        let source = fixture
            .app
            .restored_session
            .as_ref()
            .unwrap()
            .original
            .to_vec();
        fixture
            .app
            .restored_session
            .as_mut()
            .unwrap()
            .edit_original(source.into());
        until(&mut fixture.app, |app| !app.projection_receive.busy());
        assert!(!fixture.unit_present());
    } else if case == 3 || case == 9 {
        assert!(fixture.app.projection_receive.preparing());
        assert!(fixture.app.capture_session_snapshot().is_err());
        assert!(!restore_batch::guard::is_idle(&fixture.app));
        if case == 3 {
            // Pretend the lease is already expired: before cancellation it is due now.
            let started = Instant::now();
            let expiry = fixture.app.projection_receive.deadline(u64::MAX).unwrap();
            assert!((started..=Instant::now()).contains(&expiry));
            fixture.app.reset_projection_inbox();
        }
        // Deliberately skip UI polling: after background error/cancellation finishes, the uncollected Job must still retain the original slot and permission.
        let end = Instant::now() + Duration::from_secs(10);
        while !fixture.app.projection_receive.preparation_finished() {
            assert!(Instant::now() < end, "unreaped preparation deadline");
            std::thread::yield_now();
        }
        {
            let slots = (0..3)
                .map(|_| crate::live_relay_control_runtime::Slot::acquire().unwrap())
                .collect::<Vec<_>>();
            assert!(crate::live_relay_control_runtime::Slot::acquire().is_err());
            drop(slots);
        }
        assert!(fixture.app.projection_receive.preparing());
        if case == 3 {
            // The cancelled lease must not impose a zero wait, but a completed
            // unclaimed job still needs the notification-to-reap fallback.
            let started = Instant::now();
            let reap = fixture.app.projection_receive.deadline(u64::MAX).unwrap();
            let interval = Duration::from_millis(10);
            assert!((started + interval..=Instant::now() + interval).contains(&reap));
        }
        let mut retry = fixture.ticket().retry();
        assert_eq!(
            retry.activate(),
            Err(crate::projection_delivery::journal::Error::Busy)
        );
        until(&mut fixture.app, |app| !app.projection_receive.busy());
        fixture.app.projection_cleanup.flush().unwrap();
        assert_eq!(
            retry.activate(),
            Err(crate::projection_delivery::journal::Error::Changed)
        );
        fixture
            .store
            .pending()
            .unwrap()
            .pop()
            .unwrap()
            .activate()
            .unwrap();
        assert!(!fixture.unit_present());
    } else if case == 4 {
        fixture
            .app
            .authorization_owner
            .invalidate(&fixture.origin)
            .unwrap();
        until(&mut fixture.app, |app| !app.projection_receive.busy());
        assert!(!fixture.unit_present());
    } else if case == 5 {
        fixture.app.shutdown();
        assert!(!fixture.app.projection_receive.busy());
        assert!(!fixture.unit_present());
    } else if case == 7 {
        for doc in &fixture.app.documents {
            DestroyWindow(doc.window.0).unwrap();
        }
        // Match run_loop: consume the actual WM_QUIT before empty-workspace finalization, without skipping main-loop preconditions.
        crate::desktop::application::execution_test_pump::Pump::new().expect_quit(&mut fixture.app);
        assert!(!fixture.app.remote_sessions.projection_pending());
        fixture.app.finish_deleted_workspace().unwrap();
        assert!(!fixture.app.projection_receive.busy());
        assert!(!fixture.app.remote_sessions.projection_pending());
        assert!(fixture.app.workspace.units().is_empty());
        let bytes = std::fs::read(fixture.files.root().join("workspace.json")).unwrap();
        assert!(crate::session_document::decode(&bytes)
            .unwrap()
            .workspace
            .units()
            .is_empty());
    } else {
        until(&mut fixture.app, |app| !app.projection_receive.preparing());
        assert!(fixture.unit_present());
        assert!(fixture.app.projection_receive.busy());
        assert!(fixture
            .app
            .projection_receive
            .deadline(crate::desktop::surface_windows::now_ms().unwrap())
            .is_some());
        assert!(fixture
            .app
            .projection_checkpoint_inclusion(fixture.ticket())
            .is_none());
        assert!(fixture
            .app
            .documents
            .iter()
            .all(|doc| !IsWindowVisible(doc.window.0).as_bool()));
        if case == 6 {
            checkpoint_conflict(&mut fixture);
        } else {
            let mut retry = fixture.ticket().retry();
            assert_eq!(
                retry.activate(),
                Err(crate::projection_delivery::journal::Error::Busy)
            );
            {
                let slots = (0..3)
                    .map(|_| crate::live_relay_control_runtime::Slot::acquire().unwrap())
                    .collect::<Vec<_>>();
                assert!(crate::live_relay_control_runtime::Slot::acquire().is_err());
                drop(slots);
            }
            checkpoint(&mut fixture.app);
            let binding = fixture
                .app
                .projection_checkpoint_inclusion(fixture.ticket())
                .unwrap();
            let value = serde_json::to_value(binding).unwrap();
            assert_eq!(
                value["otterNativeReceive"]["intentId"],
                fixture.ticket().intent_id()
            );
            assert_eq!(
                fixture.app.authorization.borrow().projection.status,
                crate::ui_text::text("app-projection-reception-saving")
            );
            assert!(fixture.app.projection_receive.busy());
            assert_eq!(
                retry.activate(),
                Err(crate::projection_delivery::journal::Error::Busy)
            );
            if case == 8 {
                fixture.app.reset_projection_inbox();
            } else {
                fixture
                    .app
                    .authorization_owner
                    .invalidate(&fixture.origin)
                    .unwrap();
                fixture
                    .app
                    .process_authorization_with_projection(Config::from_env);
            }
            assert!(!fixture.app.projection_receive.busy());
            retry.activate().unwrap();
            assert!(fixture.unit_present());
        }
    }
    fixture.app.projection_cleanup.flush().unwrap();
    if case == 0 || case == 8 {
        assert_eq!(fixture.journal(), journal);
    } else {
        let mut expected: serde_json::Value = serde_json::from_slice(&journal).unwrap();
        expected["entries"][0]["cleanup"] = true.into();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fixture.journal()).unwrap(),
            expected
        );
        assert!(fixture.store.pending().unwrap()[0].cleanup_pending());
    }
    assert_eq!(fixture.store.pending().unwrap().len(), 1);
    if case == 7 {
        // Prove the dispatch boundary even if the worker would lose the race to connect.
        assert!(!fixture.app.authorization.borrow().projection.busy);
        fixture.app.dispatch_projection_cleanup(
            &mut |_| panic!("empty checkpoint must not prepare unlink"),
            Instant::now(),
        );
        fixture
            .app
            .add_empty_resident_state(State::new(None, false).unwrap())
            .unwrap();
        let mut attempts = 0;
        fixture.app.dispatch_projection_cleanup(
            &mut |origin| {
                assert_eq!(origin, fixture.origin);
                attempts += 1;
                Err(crate::device_authorization_config::Error::Profile)
            },
            Instant::now(),
        );
        assert_eq!(attempts, 1);
        assert!(fixture.store.pending().unwrap()[0].cleanup_pending());
    }
}

#[test]
fn projection_receive_owner_tls_to_hidden_append_and_durable_checkpoint_holds_grant_capacity_and_intent(
) {
    unsafe { run(0) }
}
#[test]
fn projection_receive_owner_cannot_retarget_ready_to_equal_bytes_in_a_new_source() {
    unsafe { run(1) }
}
#[test]
fn projection_receive_owner_preparation_rechecks_original_source_before_appending() {
    unsafe { run(2) }
}
#[test]
fn projection_receive_owner_cancel_keeps_capacity_and_blocks_capture_until_worker_is_reaped() {
    unsafe { run(3) }
}
#[test]
fn projection_receive_owner_old_grant_revocation_cannot_publish_prepared_pixels() {
    unsafe { run(4) }
}
#[test]
fn projection_receive_owner_shutdown_reaps_preparation_and_marks_without_retiring_journal() {
    unsafe { run(5) }
}
#[test]
fn projection_receive_owner_checkpoint_failure_keeps_local_unit_and_intent_without_saved_success() {
    unsafe { run(6) }
}
#[test]
fn projection_receive_owner_last_unit_drain_cannot_append_old_preparation_into_empty_workspace() {
    unsafe { run(7) }
}
#[test]
fn projection_receive_owner_cancel_after_durable_checkpoint_keeps_local_image_and_intent() {
    unsafe { run(8) }
}
#[test]
fn projection_receive_owner_preparation_failure_retains_capacity_and_intent_until_reaped() {
    unsafe { run(9) }
}
#[test]
fn projection_offline_owner_workspace_replacement_and_cancel_reject_late_preparation() {
    unsafe {
        for case in [1, 2, 3, 8, 9] {
            run_routed(case, true);
        }
    }
}
#[test]
fn projection_offline_owner_revocation_shutdown_and_last_unit_drain_cannot_append() {
    unsafe {
        for case in [4, 5, 7] {
            run_routed(case, true);
        }
    }
}
#[test]
fn projection_offline_owner_checkpoint_failure_keeps_local_image_without_saved_success() {
    unsafe { run_routed(6, true) }
}
