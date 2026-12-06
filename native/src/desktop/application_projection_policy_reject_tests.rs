//! Automatic rejection follows real query/receipt paths and still sends confirm to the server; local rejection is not disabled.
use super::*;
use crate::{desktop::workspace_profile::Profile, projection_receive_policy::Policy};
use windows::Win32::Foundation::WAIT_TIMEOUT;

#[test]
fn receive_policy_reject_automatically_queries_and_rejects_over_original_tls_single_slot() {
    let _serial = crate::loom_bridge_client::tests::execution_job::SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _com = Apartment::new().unwrap();
    let (files, identity, _) = Files::new();
    let before = std::fs::read(files.root().join("device-identity.json")).unwrap();
    let (listener, client, tls, pem) = fixture_with_pem();
    let origin = client.origin().to_owned();
    std::fs::write(files.root().join("ca.pem"), pem).unwrap();
    let server_origin = origin.clone();
    let (inbox_ready, _) = mpsc::sync_channel(1);
    let (receipt_tx, receipt_rx) = mpsc::sync_channel(1);
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    let server = std::thread::spawn(move || {
        peer::serve_routed(listener, tls, server_origin, 0, inbox_ready, false, || {
            receipt_tx.send(()).unwrap();
            reply_rx
                .recv_timeout(Duration::from_secs(3))
                .expect("test did not release the rejection receipt");
        })
    });
    unsafe {
        let mut app = application();
        app.install_projection_fixture(Profile::open(files.root()).unwrap())
            .unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while !matches!(
            app.projection_profile,
            crate::desktop::application::projection::profile::Owner::Ready { .. }
        ) {
            app.process_authorization_with_projection(Config::from_env);
            assert!(Instant::now() < end);
            std::thread::yield_now();
        }
        app.authorization.borrow_mut().request = Some(Request::ReceivePolicy(Policy::Reject));
        app.process_projection_policy();
        while app.authorization.borrow().consent.saving {
            app.process_projection_policy();
            assert!(Instant::now() < end);
            std::thread::yield_now();
        }
        assert_eq!(app.authorization.borrow().consent.policy(), Policy::Reject);
        app.authorization.borrow_mut().origin = Some(origin);
        app.authorization_owner
            .start(Task::Renew {
                client,
                store: identity,
            })
            .unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        let entry = loop {
            app.process_authorization_with_projection(|origin| config(origin, files.root()));
            let view = app.authorization.borrow();
            if !view.projection.busy && !view.projection.entries.is_empty() {
                assert_eq!(view.projection.entries.len(), 1);
                break view.projection.entries[0].clone();
            }
            assert!(Instant::now() < end, "automatic inbox query deadline");
            std::thread::sleep(Duration::from_millis(1));
        };
        // Advance scheduling input only; the TLS peer still uses a real clock.
        let due = app.projection_policy_deadline().unwrap();
        assert!(due > Instant::now());
        app.process_projection_automatic(
            &mut |_| panic!("automatic rejection started before deadline"),
            due - Duration::from_nanos(1),
        );
        assert!(!app.remote_sessions.projection_pending());
        app.process_projection_automatic(&mut |origin| config(origin, files.root()), due);
        receipt_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        {
            let mut handles = app.remote_sessions.wait_handles();
            let handle = handles.next().expect("receipt must own the remote slot");
            assert!(handles.next().is_none());
            assert_eq!(
                WaitForSingleObject(HANDLE(handle.as_raw_handle()), 0),
                WAIT_TIMEOUT
            );
        }
        assert!(app.remote_sessions.projection_pending());
        {
            let view = app.authorization.borrow();
            assert!(view.projection.busy);
            assert_eq!(view.projection.entries.len(), 1);
            assert!(Arc::ptr_eq(&view.projection.entries[0], &entry));
            assert_ne!(
                view.projection.status,
                crate::ui_text::text("app-projection-rejected")
            );
        }
        reply_tx.send(()).unwrap();
        wait_remote(&app);
        app.process_authorization_with_projection(|_| panic!("receipt must not start a request"));
        assert!(app.authorization.borrow().projection.entries.is_empty());
        assert_eq!(
            app.authorization.borrow().projection.status,
            crate::ui_text::text("app-projection-rejected")
        );
        assert_eq!(app.remote_sessions.wait_handles().count(), 0);
        assert_eq!(app.documents.len(), 1);
        app.shutdown();
    }
    let listener = server.join().unwrap();
    assert!(matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    assert_eq!(
        std::fs::read(files.root().join("device-identity.json")).unwrap(),
        before
    );
}
