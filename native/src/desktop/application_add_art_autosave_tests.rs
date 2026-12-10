//! A background checkpoint must not consume an otherwise valid Add Art intent.
use super::*;
use std::time::{Duration, Instant};

#[test]
fn add_art_waits_for_in_flight_automatic_checkpoint_without_losing_the_click() {
    unsafe {
        let _apartment = Apartment::new().unwrap();
        let mut app = app();
        let root = crate::test_temp_root()
            .join("otter-native-add-art-tests")
            .join(format!(
                "{:?}",
                windows::Win32::System::Com::CoCreateGuid().unwrap()
            ));
        std::fs::create_dir_all(&root).unwrap();
        app.install_workspace_checkpoint(
            Some(desktop::workspace_profile::Profile::open(&root).unwrap()),
            true,
        )
        .unwrap();
        let mut notify =
            |_: &Application, _: &crate::workspace_id::UnitId, message: &str, warning: bool| {
                assert!(!warning, "{message}");
            };
        app.pending_workspace_save_with(&mut notify);
        assert!(app.checkpoint_pending() && app.save_job.is_some());
        let pending = request(&app);
        let doc = &app.documents[0];
        pending.queue(doc.window.0, &doc.state).unwrap();
        app.process_art_requests(false).unwrap();
        assert_eq!(app.documents.len(), 1);
        assert!(app.documents[0].state.art_request.borrow().is_some());
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.checkpoint_pending() {
            app.pending_checkpoint_with(&mut notify);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(app.save_job.is_none());
        app.process_art_requests(false).unwrap();
        app.process_art_requests(false).unwrap();
        assert_eq!(app.documents.len(), 2);
        assert_eq!(app.workspace.links().len(), 1);
        assert!(app.documents[0].state.art_request.borrow().is_none());
        app.shutdown();
    }
}
