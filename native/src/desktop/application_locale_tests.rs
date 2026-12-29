//! Hidden owners and real isolated settings files verify both entrances without changing the user's profile.
use super::*;
use crate::{app_settings_document::Document, settings_source::Source};
use std::{fs, path::PathBuf, time::Duration};
#[path = "application_locale_lifecycle_tests.rs"]
mod lifecycle;
#[path = "settings_startup_language_tests.rs"]
mod startup_language;

struct Fixture(PathBuf);
impl Fixture {
    fn new(bytes: Option<&[u8]>) -> Self {
        let root = crate::test_temp_root();
        fs::create_dir_all(&root).unwrap();
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid().unwrap() };
        let path = root.join(format!("otter-display-language-{id:?}.json"));
        if let Some(bytes) = bytes {
            fs::write(&path, bytes).unwrap();
        }
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if self.0.exists() {
            fs::remove_file(&self.0).unwrap();
        }
    }
}
unsafe fn application(fixture: &Fixture) -> Application {
    let instance = crate::desktop::workspace_window_fixture::register();
    let state = State::new(None, false).unwrap();
    let document = DocumentWindow::create(instance, state, false).unwrap();
    let mut app = Application::new(instance, document);
    if fixture.0.exists() {
        let source = Source::new(fixture.0.clone(), fs::read(&fixture.0).unwrap()).unwrap();
        app.install_startup_settings(source).unwrap();
    } else {
        app.install_profile_target(Some(fixture.0.clone()));
    }
    crate::ui_text::set_language(app.display_language_status().language);
    app
}
fn request(id: &str, language: DisplayLanguage, revision: u64) -> RemoteRequest {
    RemoteRequest {
        request_id: id.into(),
        source: "test-loom|https://127.0.0.1|generation-1".into(),
        language,
        expected_revision: revision,
        expires_at: Instant::now() + Duration::from_secs(10),
        cancel: Arc::new(AtomicBool::new(false)),
    }
}
unsafe fn finish(app: &mut Application) {
    let until = Instant::now() + Duration::from_secs(10);
    while app.locale_blocks_exit() {
        app.process_display_language();
        assert!(Instant::now() < until, "language owner did not settle");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn local_and_remote_choices_share_persistence_and_old_retries_do_not_overwrite() {
    unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let fixture = Fixture::new(Some(
            br#"{"schemaVersion":2,"translationTargetLanguage":"en","unknown":17}"#,
        ));
        let mut app = application(&fixture);
        assert_eq!(
            app.display_language_status().language,
            DisplayLanguage::SimplifiedChinese
        );
        app.request_display_language(request("remote-1", DisplayLanguage::English, 0))
            .unwrap();
        finish(&mut app);
        let receipt = app.take_display_language_result().unwrap();
        assert_eq!(receipt.outcome, Outcome::Applied);
        assert_eq!(receipt.revision, 1);
        assert_eq!(crate::ui_text::current_language(), DisplayLanguage::English);
        app.documents[0]
            .state
            .display_language_request
            .set(Some(DisplayLanguage::SimplifiedChinese));
        finish(&mut app);
        assert_eq!(app.display_language_status().revision, 2);
        app.request_display_language(request("remote-1", DisplayLanguage::English, 0))
            .unwrap();
        let receipt = app.take_display_language_result().unwrap();
        assert_eq!(receipt.outcome, Outcome::Applied);
        assert_eq!(receipt.revision, 1);
        assert_eq!(app.display_language_status().revision, 2);
        assert_eq!(
            crate::ui_text::current_language(),
            DisplayLanguage::SimplifiedChinese
        );
        let persisted = Document::decode(&fs::read(&fixture.0).unwrap()).unwrap();
        assert_eq!(
            persisted.display_language().unwrap(),
            DisplayLanguage::SimplifiedChinese
        );
        assert_eq!(persisted.translation_options().0, "en");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&persisted.encode().unwrap()).unwrap()
                ["unknown"],
            17
        );
    }
}

#[test]
fn modal_defers_language_save_and_invalidated_remote_never_writes() {
    unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let original = br#"{"schemaVersion":2}"#;
        let fixture = Fixture::new(Some(original));
        let mut app = application(&fixture);
        let request = request("remote-modal", DisplayLanguage::English, 0);
        let cancel = request.cancel.clone();
        app.documents[0].state.file_dialog.set(true);
        app.request_display_language(request).unwrap();
        app.process_display_language();
        assert!(!app.locale_busy());
        assert_eq!(fs::read(&fixture.0).unwrap(), original);
        cancel.store(true, Ordering::Release);
        app.documents[0].state.file_dialog.set(false);
        finish(&mut app);
        assert_eq!(
            app.take_display_language_result().unwrap().outcome,
            Outcome::Expired
        );
        assert_eq!(fs::read(&fixture.0).unwrap(), original);
        assert_eq!(
            crate::ui_text::current_language(),
            DisplayLanguage::SimplifiedChinese
        );
    }
}

#[test]
fn revision_conflict_and_disk_conflict_do_not_publish_language() {
    unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let fixture = Fixture::new(Some(br#"{"schemaVersion":2}"#));
        let mut app = application(&fixture);
        app.request_display_language(request("stale", DisplayLanguage::English, 1))
            .unwrap();
        assert_eq!(
            app.take_display_language_result().unwrap().outcome,
            Outcome::Conflict
        );
        let external = br#"{"schemaVersion":2,"external":true}"#;
        fs::write(&fixture.0, external).unwrap();
        app.request_display_language(request("conflict", DisplayLanguage::English, 0))
            .unwrap();
        finish(&mut app);
        assert!(matches!(
            app.take_display_language_result().unwrap().outcome,
            Outcome::Failed(_)
        ));
        assert_eq!(app.display_language_status().revision, 0);
        assert_eq!(
            crate::ui_text::current_language(),
            DisplayLanguage::SimplifiedChinese
        );
        assert_eq!(fs::read(&fixture.0).unwrap(), external);
    }
}

#[test]
fn first_profile_is_created_and_same_language_request_still_advances_revision() {
    unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let fixture = Fixture::new(None);
        let mut app = application(&fixture);
        assert_eq!(
            app.display_language_status().language,
            DisplayLanguage::English
        );
        app.request_display_language(request("first", DisplayLanguage::English, 0))
            .unwrap();
        finish(&mut app);
        assert_eq!(
            app.take_display_language_result().unwrap().outcome,
            Outcome::Applied
        );
        let saved = Document::decode(&fs::read(&fixture.0).unwrap()).unwrap();
        assert_eq!(saved.display_language().unwrap(), DisplayLanguage::English);
        assert_eq!(saved.display_language_revision().unwrap(), 1);
    }
}

#[test]
fn preferences_shutdown_settles_unpolled_success_and_conflict_without_replaying_clears() {
    unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        for conflict in [true, false] {
            let fixture = Fixture::new(None);
            let profile = crate::capture_history::store::fixture::Root::new();
            let mut app = application(&fixture);
            app.capture_history.view.borrow_mut().profile_root = Some(profile.path().to_path_buf());
            let policy = profile.path().join("static-export-policy.json");
            let original = b"  { \"watermark\": false }  ";
            fs::write(&policy, original).unwrap();
            let mut desired = app.snapshot_preferences_draft().unwrap();
            desired.runtime_prefs.auto_update = !desired.runtime_prefs.auto_update;
            desired.watermark.enabled = true;
            app.capture_history.view.borrow_mut().clear_screenshots();
            let cleared_revision = app.capture_history.view.borrow().revision;
            app.frozen_library.borrow_mut().configure_recycle =
                Some(app.documents[0].state.unit_id.clone());
            if conflict {
                fs::write(&fixture.0, b"external").unwrap();
            }
            app.edit_preferences_with(|_, _, _, _, _| Some(desired.clone()))
                .unwrap();
            assert!(app.locale.preferences.is_some());
            let written = fs::read(&policy).unwrap();
            assert_ne!(written, original);
            app.shutdown();
            assert!(app.locale.preferences.is_none() && app.locale.job.is_none());
            assert!(app.capture_history.view.borrow().cleared);
            assert_eq!(app.capture_history.view.borrow().revision, cleared_revision);
            if conflict {
                assert!(app.error.is_some());
                assert_eq!(fs::read(&fixture.0).unwrap(), b"external");
                assert_eq!(fs::read(&policy).unwrap(), original);
            } else {
                assert_eq!(fs::read(&policy).unwrap(), written);
                let saved = Document::decode(&fs::read(&fixture.0).unwrap()).unwrap();
                assert!(saved.local_runtime_prefs().unwrap() == desired.runtime_prefs);
            }
            fs::remove_file(policy).unwrap();
            fs::remove_file(profile.path().join(".loom-watermark.lock")).unwrap();
        }
    }
}

#[test]
fn theme_only_save_reopens_and_preserves_unknown_settings() {
    use neuro_mini_ui::theme::Preference;
    for invalid in [r#""blue""#, "false", "null", "17"] {
        let bytes = format!(r#"{{"schemaVersion":2,"uiTheme":{invalid}}}"#);
        assert_eq!(
            Document::decode(bytes.as_bytes()).err().as_deref(),
            Some("Invalid uiTheme")
        );
    }
    unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let fixture = Fixture::new(Some(br#"{"schemaVersion":2,"unknown":17}"#));
        let mut expected = Preference::Dark;
        for mode in [Preference::Light, Preference::System, Preference::Dark] {
            let mut app = application(&fixture);
            let mut desired = app.snapshot_preferences_draft().unwrap();
            assert_eq!(desired.general.theme, expected);
            assert_eq!(app.appearance.ui_theme(), expected);
            desired.general.theme = mode;
            app.frozen_library.borrow_mut().configure_recycle =
                Some(app.documents[0].state.unit_id.clone());
            app.edit_preferences_with(|_, _, _, _, _| Some(desired.clone()))
                .unwrap();
            finish(&mut app);
            assert_eq!(app.appearance.ui_theme(), mode);
            let bytes = fs::read(&fixture.0).unwrap();
            assert_eq!(Document::decode(&bytes).unwrap().ui_theme().unwrap(), mode);
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["unknown"],
                17
            );
            app.shutdown();
            expected = mode;
        }
    }
}

#[test]
fn preferences_transaction_revalidates_busy_owner_rolls_back_conflict_and_leaves_history_alone() {
    unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let fixture = Fixture::new(None);
        let profile = crate::capture_history::store::fixture::Root::new();
        let mut app = application(&fixture);
        app.capture_history.view.borrow_mut().profile_root = Some(profile.path().to_path_buf());
        let queue = |app: &Application| {
            app.frozen_library.borrow_mut().configure_recycle =
                Some(app.documents[0].state.unit_id.clone())
        };
        let original = app.snapshot_preferences_draft().unwrap();
        let mut desired = original.clone();
        desired.runtime_prefs.auto_update = !original.runtime_prefs.auto_update;
        desired.general.language = DisplayLanguage::English;
        desired.watermark.enabled = !original.watermark.enabled;
        desired.general.theme = neuro_mini_ui::theme::Preference::Light;
        queue(&app);
        assert_eq!(
            app.edit_preferences_with(|app, _, _, _, _| {
                app.exit_requested.set(true);
                Some(desired.clone())
            })
            .unwrap_err()
            .code(),
            E_ABORT
        );
        app.exit_requested.set(false);
        assert!(app.snapshot_preferences_draft().unwrap() == original);
        fs::write(&fixture.0, b"conflicting content").unwrap();
        queue(&app);
        app.edit_preferences_with(|_, _, _, _, _| Some(desired.clone()))
            .unwrap();
        assert!(!app.capture_history.view.borrow().cleared);
        let mut job = app.locale.job.take().unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        let result = loop {
            if let Some(result) = job.poll() {
                break result;
            }
            assert!(Instant::now() < until);
            std::thread::yield_now();
        };
        assert!(app
            .locale
            .preferences
            .take()
            .unwrap()
            .settle(&mut app, result)
            .is_err());
        assert_eq!(fs::read(&fixture.0).unwrap(), b"conflicting content");
        assert!(!profile.path().join("static-export-policy.json").exists());
        assert!(!app.capture_history.view.borrow().cleared);
        assert!(app.snapshot_preferences_draft().unwrap() == original);
        let target = Fixture::new(None);
        app.install_profile_target(Some(target.0.clone()));
        queue(&app);
        app.edit_preferences_with(|_, _, _, _, _| Some(desired.clone()))
            .unwrap();
        assert!(!app.capture_history.view.borrow().cleared);
        finish(&mut app);
        assert!(!app.capture_history.view.borrow().cleared);
        let disk = Source::new(target.0.clone(), fs::read(&target.0).unwrap()).unwrap();
        assert_eq!(
            disk.document().display_language().unwrap(),
            desired.general.language
        );
        assert!(disk.document().local_runtime_prefs().unwrap() == desired.runtime_prefs);
        assert_eq!(
            app.snapshot_preferences_draft().unwrap().watermark,
            desired.watermark
        );
        queue(&app);
        app.edit_preferences_with(|app, _, _, _, draft| {
            assert!(app.shortcut_policy.borrow().chord("tool.blur").is_some());
            app.shortcut_policy
                .borrow_mut()
                .set_chord("tool.blur", None);
            Some(draft)
        })
        .unwrap();
        assert_eq!(app.shortcut_policy.borrow().chord("tool.blur"), None);
        app.shutdown();
    }
}
