//! Drive the real four controls on a private input desktop. No physical input or user profile.
use super::*;
use crate::{
    capture_history::{
        self,
        store::{fixture::Root, Store},
    },
    desktop::{
        preferences_dialog::Session, workspace_window_fixture::with_private_input_desktop,
        Apartment,
    },
    session_library::Kind,
    ui_text::text,
};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;

unsafe fn application(root: &Root) -> Application {
    let app = chrome::tests::app();
    app.capture_history.view.borrow_mut().profile_root = Some(root.path().to_owned());
    app
}

unsafe fn open(app: &mut Application) {
    let draft = app.preferences_from_snapshot(None).unwrap();
    app.preferences_window = Session::open(
        app.documents[0].window.0,
        Page::Cache,
        None,
        draft,
        None,
        app.naming_document.clone(),
        false,
    );
    assert!(app.preferences_window.is_some());
    app.process_recycle_settings(false).unwrap();
}

fn display(app: &Application) -> (StorageStats, String) {
    app.preferences_window.as_ref().unwrap().storage_display()
}

unsafe fn click(app: &mut Application, action: Clear, expected_enabled: bool) -> HWND {
    let (hwnd, point, enabled) = app
        .preferences_window
        .as_ref()
        .unwrap()
        .storage_control(action);
    assert_eq!(enabled, expected_enabled);
    SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(point));
    SendMessageW(hwnd, WM_LBUTTONUP, None, Some(point));
    hwnd
}

unsafe fn settle(app: &mut Application) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.storage_cleanup.is_some() {
        app.capture_history.poll();
        app.process_recycle_settings(false).unwrap();
        app.process_reference(false).unwrap();
        assert!(Instant::now() < deadline, "storage worker did not settle");
        std::thread::yield_now();
    }
}

fn libraries() -> crate::session_source::Source {
    let entries = serde_json::json!([{
        "entryId":"entry", "sourceStickerId":"old", "createdAt":"legacy",
        "snapshot":{"id":"old", "x":0, "y":0, "w":32, "h":32}
    }]);
    serde_json::to_vec(&serde_json::json!({
        "documentRevision":9, "stickers":[], "links":[],
        "recycleBin":entries, "referenceLibrary":entries
    }))
    .unwrap()
    .into()
}

unsafe fn resolve(app: &mut Application, hwnd: HWND, apply: bool) {
    if apply {
        assert!(app.preferences_window.as_mut().unwrap().translate(&MSG {
            hwnd,
            message: WM_KEYDOWN,
            wParam: WPARAM(VK_RETURN.0 as usize),
            ..Default::default()
        }));
        assert!(app.preferences_window.as_ref().unwrap().applying());
    } else {
        SendMessageW(hwnd, WM_CLOSE, None, None);
    }
}

#[test]
fn preferences_library_buttons_refresh_one_row_and_never_replay_on_apply_or_cancel() {
    with_private_input_desktop(|| unsafe {
        let _com = Apartment::new().unwrap();
        for (kind, expected, apply) in [
            (Kind::RecycleBin, (0, 1), false),
            (Kind::ReferenceLibrary, (1, 0), true),
        ] {
            let root = Root::new();
            let mut app = application(&root);
            app.restored_session.as_mut().unwrap().original = libraries();
            open(&mut app);
            let action = Clear::Library(kind);
            let hwnd = click(&mut app, action, true);
            click(&mut app, action, false);
            app.process_recycle_settings(false).unwrap();
            assert!(app.clearing_preferences_library(), "{kind:?}");
            assert_eq!(display(&app).1, text("preferences-storage-clearing"));
            click(&mut app, action, false);
            settle(&mut app);
            let (stats, status) = display(&app);
            assert_eq!(
                (stats.recycle_count, stats.favorite_count),
                expected,
                "{kind:?}"
            );
            assert!(status.is_empty());
            let source = &app.restored_session.as_ref().unwrap().original;
            assert_eq!(
                preferences_dialog::preferences_storage::library_counts(Some(source)),
                expected
            );
            assert_eq!(crate::session_document::decode(source).unwrap().revision, 9);
            click(&mut app, action, false);
            // A later entry in the cleared library must survive either parent action.
            let newer = libraries();
            app.restored_session.as_mut().unwrap().original = newer.clone();
            resolve(&mut app, hwnd, apply);
            app.process_recycle_settings(false).unwrap();
            assert!(app.preferences_window.is_none());
            assert!(app.storage_cleanup.is_none() && app.save_job.is_none());
            assert!(app
                .restored_session
                .as_ref()
                .unwrap()
                .original
                .same_storage(&newer));
            app.shutdown();
        }
    });
}

#[test]
fn preferences_library_clear_outlives_immediate_cancel_without_blocking_apply() {
    with_private_input_desktop(|| unsafe {
        let _com = Apartment::new().unwrap();
        for apply in [false, true] {
            let root = Root::new();
            let mut app = application(&root);
            app.restored_session.as_mut().unwrap().original = libraries();
            open(&mut app);
            let hwnd = click(&mut app, Clear::Library(Kind::ReferenceLibrary), true);
            resolve(&mut app, hwnd, apply);
            app.process_recycle_settings(false).unwrap();
            assert!(app.clearing_preferences_library());
            assert_eq!(app.preferences_window.is_some(), apply);
            settle(&mut app);
            assert!(app.preferences_window.is_none() && app.save_job.is_none());
            let source = &app.restored_session.as_ref().unwrap().original;
            assert_eq!(
                preferences_dialog::preferences_storage::library_counts(Some(source)),
                (1, 0)
            );
            app.shutdown();
        }
    });
}

#[test]
fn preferences_library_rejects_equal_count_replacement_and_stale_worker_receipt() {
    with_private_input_desktop(|| unsafe {
        let _com = Apartment::new().unwrap();
        let root = Root::new();
        let mut app = application(&root);
        app.restored_session.as_mut().unwrap().original = libraries();
        open(&mut app);
        let action = Clear::Library(Kind::RecycleBin);
        click(&mut app, action, true);
        let replacement = libraries();
        app.restored_session.as_mut().unwrap().original = replacement.clone();
        app.process_recycle_settings(false).unwrap();
        assert!(app.save_job.is_none());
        assert_eq!(display(&app).1, text("preferences-storage-changed"));
        click(&mut app, action, true);
        app.process_recycle_settings(false).unwrap();
        assert!(app.clearing_preferences_library());
        app.documents[0].state.canvas.borrow_mut().normal_opacity = 0.4;
        settle(&mut app);
        assert_eq!(display(&app).1, text("preferences-storage-failed"));
        assert_eq!(display(&app).0.recycle_count, 1);
        assert!(app
            .restored_session
            .as_ref()
            .unwrap()
            .original
            .same_storage(&replacement));
        app.shutdown();
    });
}

fn screenshot(pixel: u8) -> capture_history::Screenshot {
    let image = crate::image_decode::Image {
        width: 1,
        height: 1,
        pixels: vec![pixel, 0, 0, 255].into(),
    };
    capture_history::image::capture("unit".into(), &image, u64::from(pixel)).unwrap()
}

#[test]
fn preferences_history_flushes_after_older_save_and_preserves_new_capture_on_cancel() {
    with_private_input_desktop(|| unsafe {
        let _com = Apartment::new().unwrap();
        let root = Root::new();
        let mut app = application(&root);
        app.capture_history.install(Some(root.path().to_owned()));
        app.capture_history.shutdown();
        app.capture_history
            .view
            .borrow_mut()
            .screenshot(screenshot(11));
        app.capture_history.poll();
        open(&mut app);
        let hwnd = click(&mut app, Clear::History, true);
        app.process_recycle_settings(false).unwrap();
        assert_eq!(display(&app).0.history_count, 0);
        assert!(app
            .capture_history
            .view
            .borrow()
            .data
            .screenshots
            .is_empty());
        settle(&mut app);
        assert!(display(&app).1.is_empty());
        // The history owner keeps its exclusive writer lease until drop. Read the
        // committed file, not the in-memory view or a second writer's default data.
        assert!(Store::open(root.path()).is_err());
        let bytes = std::fs::read(root.path().join("history.json")).unwrap();
        assert!(capture_history::Data::decode(&bytes)
            .unwrap()
            .screenshots
            .is_empty());
        click(&mut app, Clear::History, false);
        app.capture_history
            .view
            .borrow_mut()
            .screenshot(screenshot(22));
        SendMessageW(hwnd, WM_CLOSE, None, None);
        app.process_recycle_settings(false).unwrap();
        assert!(app.preferences_window.is_none());
        app.shutdown();
        drop(app);
        let (_, saved) = Store::open(root.path()).unwrap();
        assert_eq!(saved.screenshots.len(), 1);
    });
}

#[test]
fn preferences_history_rejects_clear_while_new_capture_is_queued_or_encoding() {
    with_private_input_desktop(|| unsafe {
        let _com = Apartment::new().unwrap();
        for (case, encoding) in [("queued", false), ("encoding", true)] {
            let root = Root::new();
            let mut app = application(&root);
            let view = app.capture_history.view.clone();
            view.borrow_mut().screenshot(screenshot(11));
            open(&mut app);
            let revision = view.borrow().revision;
            click(&mut app, Clear::History, true);
            view.borrow_mut().capture(
                "new-capture".into(),
                crate::image_decode::Image {
                    width: 1,
                    height: 1,
                    pixels: vec![22, 0, 0, 255].into(),
                },
            );
            if encoding {
                app.capture_history.poll();
            }
            assert_eq!(view.borrow().revision, revision, "{case}");
            app.process_recycle_settings(false).unwrap();
            assert_eq!(
                display(&app).1,
                text("preferences-storage-changed"),
                "{case}"
            );
            assert!(app.storage_cleanup.is_none(), "{case}");
            {
                let current = view.borrow();
                assert!(!current.cleared, "{case}");
                assert_eq!(current.revision, revision, "{case}");
                assert_eq!(current.data.screenshots.len(), 1, "{case}");
                assert_eq!(
                    current.captures.len(),
                    if encoding { 0 } else { 1 },
                    "{case}"
                );
                assert_eq!(current.encoding.is_some(), encoding, "{case}");
            }
            app.capture_history.shutdown();
            app.process_recycle_settings(false).unwrap();
            assert_eq!(display(&app).0.history_count, 2, "{case}");
            for id in ["unit", "new-capture"] {
                assert!(
                    view.borrow()
                        .data
                        .screenshots
                        .iter()
                        .any(|entry| entry.id == id),
                    "{case}: missing {id}"
                );
            }
            app.shutdown();
        }
    });
}

#[test]
fn preferences_history_rejects_stale_click_and_reports_unavailable_store() {
    with_private_input_desktop(|| unsafe {
        let _com = Apartment::new().unwrap();
        let root = Root::new();
        let mut app = application(&root);
        app.capture_history
            .view
            .borrow_mut()
            .screenshot(screenshot(1));
        open(&mut app);
        click(&mut app, Clear::History, true);
        app.capture_history
            .view
            .borrow_mut()
            .screenshot(screenshot(2));
        app.process_recycle_settings(false).unwrap();
        assert_eq!(display(&app).1, text("preferences-storage-changed"));
        assert!(!app.capture_history.view.borrow().cleared);
        click(&mut app, Clear::History, true);
        app.process_recycle_settings(false).unwrap();
        settle(&mut app);
        assert_eq!(display(&app).0.history_count, 0);
        assert_eq!(display(&app).1, text("preferences-storage-history-unsaved"));
        app.shutdown();
    });
}

#[test]
fn preferences_cache_recounts_leases_and_finishes_after_immediate_cancel() {
    with_private_input_desktop(|| unsafe {
        let _com = Apartment::new().unwrap();
        let root = Root::new();
        let mut app = application(&root);
        let signal = AtomicBool::new(false);
        let stage = |name| {
            let png = include_bytes!("../../assets/branding/32x32.png").to_vec();
            crate::clipboard_cache::stage(root.path(), name, png.into(), &signal).unwrap()
        };
        let owned = stage("owned").commit(&signal).unwrap();
        let (leased, lease) = stage("leased").commit_leased(&signal).unwrap();
        open(&mut app);
        assert_eq!(display(&app).0.temp_files, 2);
        click(&mut app, Clear::Cache, true);
        app.process_recycle_settings(false).unwrap();
        settle(&mut app);
        assert!(!owned.exists() && leased.exists());
        let stats = display(&app).0;
        assert_eq!(
            (stats.temp_files, stats.temp_bytes),
            (1, leased.metadata().unwrap().len())
        );
        drop(lease);
        let hwnd = click(&mut app, Clear::Cache, true);
        SendMessageW(hwnd, WM_CLOSE, None, None);
        app.process_recycle_settings(false).unwrap();
        assert!(app.preferences_window.is_none() && app.storage_cleanup.is_some());
        settle(&mut app);
        assert!(!leased.exists());
        open(&mut app);
        assert_eq!(display(&app).0.temp_files, 0);
        click(&mut app, Clear::Cache, false);
        app.process_recycle_settings(false).unwrap();
        assert!(app.storage_cleanup.is_none());
        app.shutdown();
        let dir = root.path().join("clipboard_cache");
        std::fs::remove_file(dir.join("cache.lock")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    });
}
