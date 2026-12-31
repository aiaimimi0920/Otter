//! Hidden HWNDs plus real background file reads; inject path selection only, without opening a file dialog.
use super::*;
#[path = "application_art_issuer_tests.rs"]
mod art_issuer_tests;
#[path = "application_local_art_tests.rs"]
mod local_art_tests;
#[cfg(any(not(feature = "scoped-tests"), feature = "test-save"))]
#[path = "application_naming_save_tests.rs"]
mod save_tests;
#[cfg(any(not(feature = "scoped-tests"), feature = "test-save"))]
#[path = "application_shortcut_transaction_tests.rs"]
mod shortcut_transactions;
use std::{
    fs,
    io::Write,
    time::{Duration, Instant},
};

struct Fixture(PathBuf);
struct Environment {
    _apartment: crate::desktop::Apartment,
    _serial: std::sync::MutexGuard<'static, ()>,
}
unsafe fn environment() -> Environment {
    let serial = crate::loom_bridge_client::tests::execution_job::SERIAL
        .lock()
        .unwrap();
    let apartment = crate::desktop::Apartment::new().unwrap();
    crate::desktop::workspace_window_fixture::register();
    Environment {
        _apartment: apartment,
        _serial: serial,
    }
}
impl Fixture {
    fn new(bytes: &[u8]) -> Self {
        let root = crate::test_temp_root();
        fs::create_dir_all(&root).unwrap();
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid().unwrap() };
        let path = root.join(format!("otter-naming-{id:?}.json"));
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap()
            .write_all(bytes)
            .unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_file(&self.0).unwrap();
    }
}
unsafe fn app() -> Application {
    let instance = HINSTANCE(
        windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
            .unwrap()
            .0,
    );
    let first = DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
    Application::new(instance, first)
}
unsafe fn queue(app: &Application) {
    let doc = &app.documents[0];
    super::super::commands::execute(
        doc.window.0,
        &doc.state,
        super::super::commands::IMPORT_NAMING,
    )
    .unwrap();
}
unsafe fn finish(app: &mut Application) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.naming_import_job.is_some() {
        app.pending_naming_import_with(|_, _| panic!("unexpected dialog"))?;
        assert!(Instant::now() < deadline, "naming import deadline");
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

#[test]
fn naming_import_reaps_via_application_wait_after_last_notification() {
    use crate::desktop::loom_execution_tasks::reap_fixture::{Gate, WAIT};
    unsafe {
        let _environment = environment();
        let fixture = Fixture::new(
            br#"{"schemaVersion":2,"fileNaming":{"stickerSavePattern":"reaped_{shortId}"}}"#,
        );
        let mut app = app();
        let wake = app.execution_wake.callback();
        let gate = Gate::new(move || wake());
        let state = &app.documents[0].state;
        app.naming_import_job = Some(Pending {
            origin: state.unit_id.clone(),
            origin_dialog: state.file_dialog.clone(),
            before: app.naming.borrow().clone(),
            before_cache: app.cache_policy.get(),
            before_recycle: app.recycle_policy,
            before_appearance: app.import_appearance(),
            job: crate::desktop::naming_import_job::Job::start(
                fixture.0.clone(),
                gate.notify.clone(),
            )
            .unwrap(),
        });
        gate.noticed.recv_timeout(WAIT).unwrap();
        assert!(PeekMessageW(
            &mut MSG::default(),
            None,
            WM_APP + 92,
            WM_APP + 92,
            PM_REMOVE
        )
        .as_bool());
        app.pending_windows(false).unwrap();
        app.pending_naming_import_with(|_, _| panic!("unexpected dialog"))
            .unwrap();
        assert!(app.naming_import_job.is_some());
        assert_eq!(*app.naming.borrow(), Settings::default());
        let pump = super::super::execution_test_pump::Pump::new();
        while pump.step(&mut app) != WM_NULL {}
        assert!(app.naming_import_job.is_some());
        gate.release.send(()).unwrap();
        while app.naming_import_job.is_some() {
            pump.step(&mut app);
            app.pending_naming_import_with(|_, _| panic!("unexpected dialog"))
                .unwrap();
        }
        assert_eq!(app.naming.borrow().sticker_save_pattern, "reaped_{shortId}");
        assert!(gate.noticed.try_recv().is_err());
    }
}

#[test]
fn pin_interaction_naming_import_cannot_clear_applied_redaction() {
    unsafe {
        let _environment = environment();
        let current = Fixture::new(
            br#"{"schemaVersion":2,"pinInteraction":{"revision":1,
            "lastRequest":{"source":"loom|device|generation","id":"previous"},
            "policy":{"doubleClickAction":"minify","forceRedaction":true}}}"#,
        );
        let legacy = Fixture::new(br#"{"fileNaming":{"stickerSavePattern":"not-installed"}}"#);
        let mut app = app();
        let loaded =
            crate::desktop::settings_startup::resolve_in_profile(Some(&current.0), true, None)
                .unwrap();
        loaded.install(&app.documents[0].state).unwrap();
        app.install_startup_settings(loaded.source.unwrap())
            .unwrap();
        assert!(app.documents[0].state.force_redaction());
        let before = app.naming_document.clone();
        queue(&app);
        app.pending_naming_import_with(|_, _| Ok(Some(legacy.0.clone())))
            .unwrap();
        let error = finish(&mut app).unwrap_err();
        assert_eq!(error.code(), E_ABORT);
        assert!(app.documents[0].state.force_redaction());
        assert!(std::sync::Arc::ptr_eq(&before, &app.naming_document));
        assert_eq!(*app.naming.borrow(), Settings::default());
        assert!(app.naming_import_job.is_none());
    }
}

#[test]
fn invalid_recycle_or_newer_policy_does_not_partially_install_import() {
    unsafe {
        let _environment = environment();
        for stale in [false, true] {
            let bytes = if stale {
                br#"{"fileNaming":{"stickerSavePattern":"must-not-install"},"cache":{"recycleBinMaxEntries":2}}"#.as_slice()
            } else {
                br#"{"fileNaming":{"stickerSavePattern":"must-not-install"},"cache":{"recycleBinMaxEntries":501}}"#.as_slice()
            };
            let fixture = Fixture::new(bytes);
            let mut app = app();
            let before = app.naming_document.clone();
            queue(&app);
            app.pending_naming_import_with(|_, _| Ok(Some(fixture.0.clone())))
                .unwrap();
            if stale {
                app.recycle_policy.recycle_bin_max_entries = 3;
            }
            let expected = app.recycle_policy;
            assert!(finish(&mut app).is_err());
            assert_eq!(*app.naming.borrow(), Settings::default());
            assert_eq!(app.recycle_policy, expected);
            assert!(std::sync::Arc::ptr_eq(&before, &app.naming_document));
            assert!(app.naming_source.is_none());
            assert!(app.naming_import_job.is_none());
            assert_eq!(fs::read(&fixture.0).unwrap(), bytes);
        }
        let bad_cache = Fixture::new(
            br#"{"fileNaming":{"stickerSavePattern":"must-not-install"},"cache":{"tempCacheMaxBytes":1}}"#,
        );
        let mut app = app();
        queue(&app);
        app.pending_naming_import_with(|_, _| Ok(Some(bad_cache.0.clone())))
            .unwrap();
        assert!(finish(&mut app).is_err());
        assert_eq!(*app.naming.borrow(), Settings::default());
    }
}

#[test]
fn menu_cancel_coalesces_and_stale_selection_preserves_settings() {
    unsafe {
        let _environment = environment();
        let mut app = app();
        queue(&app);
        queue(&app);
        app.documents[0].state.file_dialog.set(true);
        app.pending_naming_import_with(|_, _| panic!("modal must defer selection"))
            .unwrap();
        assert!(app.documents[0].state.naming_import_requested.get());
        app.documents[0].state.file_dialog.set(false);
        app.pending_naming_import_with(|_, _| Ok(None)).unwrap();
        app.pending_naming_import_with(|_, _| panic!("duplicate request"))
            .unwrap();
        assert!(app.naming_import_job.is_none());
        queue(&app);
        assert!(app
            .pending_naming_import_with(|_, state| {
                state.naming.borrow_mut().sticker_save_pattern = "changed".into();
                Ok(Some(PathBuf::from("C:/not-opened.json")))
            })
            .is_err());
        assert_eq!(app.naming.borrow().sticker_save_pattern, "changed");
        assert!(app.naming_import_job.is_none());
    }
}

#[test]
fn real_worker_imports_without_modifying_source_and_releases_handle() {
    unsafe {
        let _environment = environment();
        let bytes = br#"{"schemaVersion":2,"fileNaming":{"stickerSavePattern":"imported_{shortId}"},"other":17}"#;
        let fixture = Fixture::new(bytes);
        let mut app = app();
        queue(&app);
        app.pending_naming_import_with(|_, _| Ok(Some(fixture.0.clone())))
            .unwrap();
        queue(&app);
        app.pending_naming_import_with(|_, _| panic!("busy request must coalesce"))
            .unwrap();
        finish(&mut app).unwrap();
        assert_eq!(
            app.naming.borrow().sticker_save_pattern,
            "imported_{shortId}"
        );
        assert_eq!(
            app.documents[0].state.naming.borrow().sticker_save_pattern,
            "imported_{shortId}"
        );
        assert_eq!(fs::read(&fixture.0).unwrap(), bytes);
        drop(fixture);
    }
}

#[test]
fn closed_origin_and_oversized_file_are_rejected() {
    unsafe {
        let _environment = environment();
        for oversized in [false, true] {
            let bytes = if oversized {
                vec![b' '; crate::app_settings_document::MAX_BYTES + 1]
            } else {
                br#"{"fileNaming":{"stickerSavePattern":"must-not-install"}}"#.to_vec()
            };
            let fixture = Fixture::new(&bytes);
            let mut app = app();
            queue(&app);
            app.pending_naming_import_with(|_, _| Ok(Some(fixture.0.clone())))
                .unwrap();
            if !oversized {
                SendMessageW(app.documents[0].window.0, WM_CLOSE, None, None);
            }
            let expected = if oversized {
                "Session file exceeds budget"
            } else {
                "Naming import requester closed"
            };
            assert_eq!(finish(&mut app).unwrap_err().message(), expected);
            assert_eq!(*app.naming.borrow(), Settings::default());
            assert!(app.naming_import_job.is_none());
            assert_eq!(fs::read(&fixture.0).unwrap(), bytes);
        }
    }
}

#[test]
fn invalid_file_and_late_result_do_not_replace_current_settings() {
    unsafe {
        let _environment = environment();
        for (bytes, edit, expected) in [
            (
                br#"{"schemaVersion":3}"#.as_slice(),
                None,
                "Unsupported app settings schemaVersion",
            ),
            (
                br#"{"fileNaming":{"stickerSavePattern":"imported"}}"#.as_slice(),
                Some("newer"),
                "Naming settings changed during import",
            ),
        ] {
            let fixture = Fixture::new(bytes);
            let mut app = app();
            queue(&app);
            app.pending_naming_import_with(|_, _| Ok(Some(fixture.0.clone())))
                .unwrap();
            if let Some(edit) = edit {
                app.naming.borrow_mut().sticker_save_pattern = edit.into();
            }
            let before = app.naming.borrow().clone();
            assert_eq!(finish(&mut app).unwrap_err().message(), expected);
            assert!(app.naming_import_job.is_none());
            assert_eq!(*app.naming.borrow(), before);
            assert_eq!(fs::read(&fixture.0).unwrap(), bytes);
        }
    }
}

#[test]
fn late_import_preserves_newer_ruler_and_opacity_preferences() {
    unsafe {
        let _environment = environment();
        let bytes =
            br#"{"schemaVersion":2,"fileNaming":{"stickerSavePattern":"must-not-install"}}"#;
        let fixture = Fixture::new(bytes);
        for setting in ["ruler", "opacity floor"] {
            let mut app = app();
            let original_document = app.naming_document.clone();
            queue(&app);
            app.pending_naming_import_with(|_, _| Ok(Some(fixture.0.clone())))
                .unwrap();
            let state = &app.documents[0].state;
            if setting == "ruler" {
                let mut options = state.ruler_options.get();
                options.single = !options.single;
                state.ruler_options.set(options);
            } else {
                state.opacity_floor_locked.set(false);
            }
            state.ruler_update_requested.set(true);
            let expected_ruler = app.ruler_options.get();
            let expected_opacity = app.opacity_floor_locked.get();

            let error = finish(&mut app).expect_err(setting);
            assert_eq!(error.code(), E_ABORT, "{setting}");
            assert_eq!(
                error.message(),
                "Ruler or pin opacity settings changed during import",
                "{setting}"
            );
            assert_eq!(app.ruler_options.get(), expected_ruler, "{setting}");
            assert_eq!(
                app.opacity_floor_locked.get(),
                expected_opacity,
                "{setting}"
            );
            assert_eq!(*app.naming.borrow(), Settings::default(), "{setting}");
            assert!(std::sync::Arc::ptr_eq(
                &original_document,
                &app.naming_document
            ));
            assert!(app.naming_source.is_none());
            assert!(app.naming_import_job.is_none());
            assert!(app.ruler_update_requested.get());
            assert_eq!(fs::read(&fixture.0).unwrap(), bytes);
        }
    }
}

#[test]
fn replacement_window_with_same_unit_id_cannot_receive_old_import() {
    unsafe {
        let _environment = environment();
        let fixture = Fixture::new(br#"{"fileNaming":{"stickerSavePattern":"old-owner"}}"#);
        let mut app = app();
        queue(&app);
        app.pending_naming_import_with(|_, _| Ok(Some(fixture.0.clone())))
            .unwrap();
        let mut state = State::new(None, false).unwrap();
        state.unit_id = app.documents[0].state.unit_id.clone();
        state.naming = app.naming.clone();
        let replacement = DocumentWindow::create(app.instance, state, false).unwrap();
        app.documents[0] = replacement;
        assert!(finish(&mut app).is_err());
        assert_eq!(*app.naming.borrow(), Settings::default());
    }
}
