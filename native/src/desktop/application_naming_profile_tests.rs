//! Initial profile saving still uses no-overwrite publication; explicitly isolate the test directory and clean up known paths only.
use super::*;

fn request_ruler_defaults(state: &State) -> crate::app_settings_document::RulerOptions {
    let options = crate::app_settings_document::RulerOptions {
        kind: otter_core::pixel_rulers::Kind::Angle,
        visibility: otter_core::pixel_rulers::Visibility::Export,
        single: true,
    };
    state.ruler_options.set(options);
    state.ruler_update_requested.set(true);
    options
}

#[test]
fn cancelled_save_as_preserves_queued_ruler_defaults_without_saving_unrelated_edits() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _environment = environment();
        let files = Files::new();
        let mut app = app();
        load(&mut app, &files);
        app.naming.borrow_mut().sticker_save_pattern = "not authorized to save".into();
        let expected = request_ruler_defaults(&app.documents[0].state);
        queue_save(&app);
        let hwnd = app.documents[0].window.0;
        let mut choices = 0;
        app.pending_naming_save_auto_with(|owner, _| {
            assert_eq!(owner, hwnd);
            choices += 1;
            Ok(None)
        })
        .unwrap();
        assert_eq!(choices, 1, "Save As keeps its explicit chooser");
        assert!(app.naming_save_job.is_none());
        assert_eq!(fs::read(files.source()).unwrap(), BASE);
        assert!(app.naming_autosave_blocks_exit());
        assert!(app
            .naming_save_reap_deadline()
            .is_some_and(|due| due <= Instant::now()));
        settle(&mut app).unwrap();
        let saved =
            crate::app_settings_document::Document::decode(&fs::read(files.source()).unwrap())
                .unwrap();
        assert_eq!(saved.ruler_options().unwrap(), expected);
        assert_eq!(saved.naming(), &Settings::default());
        assert!(!files.target().exists());
        assert!(!app.naming_autosave_blocks_exit());
    });
}

#[test]
fn closing_requesting_pin_before_or_during_ruler_save_preserves_default_and_source_checks() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _environment = environment();
        for (start_first, replace_source) in [(false, false), (true, false), (true, true)] {
            let files = Files::new();
            let mut app = app();
            load(&mut app, &files);
            let pin = State::new(
                Some(crate::image_decode::Image {
                    width: 16,
                    height: 16,
                    pixels: [17, 33, 49, 255].repeat(16 * 16).into(),
                }),
                true,
            )
            .unwrap();
            app.add_state(pin, false).unwrap();
            let hwnd = app.documents[1].window.0;
            let expected = request_ruler_defaults(&app.documents[1].state);
            if start_first {
                tick(&mut app).unwrap();
                assert!(app.naming_save_job.is_some());
            }
            SendMessageW(hwnd, WM_CLOSE, None, None);
            app.collect_closed(); // The production loop reaps closed pins before polling settings.
            assert_eq!(app.documents.len(), 1);
            assert!(app.naming_autosave_blocks_exit());
            if replace_source {
                app.naming_document = Default::default();
                assert!(settle(&mut app).is_err());
                assert_eq!(fs::read(files.source()).unwrap(), BASE);
            } else {
                settle(&mut app).unwrap();
                let saved = crate::app_settings_document::Document::decode(
                    &fs::read(files.source()).unwrap(),
                )
                .unwrap();
                assert_eq!(saved.ruler_options().unwrap(), expected);
            }
            assert!(!app.naming_autosave_blocks_exit());
            tick(&mut app).unwrap();
            assert!(
                app.naming_save_job.is_none(),
                "completion or failure must not spin"
            );
            assert!(app.naming_save_reap_deadline().is_none());
        }
    });
}

#[test]
fn ruler_profile_real_worker_coalesces_and_restart_installs_latest_options() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use otter_core::pixel_rulers::{Kind, Visibility};
        let _environment = environment();
        let files = Files::new();
        let profile = Profile(files.0.join("ruler-profile"));
        let mut app = app();
        app.install_profile_target(Some(profile.target()));
        assert_eq!(app.ruler_options.get(), Default::default());
        assert!(!app.naming_autosave.get());
        let first = crate::app_settings_document::RulerOptions {
            kind: Kind::Angle,
            visibility: Visibility::Export,
            single: true,
        };
        app.ruler_options.set(first);
        app.naming.borrow_mut().sticker_save_pattern = "unsaved unrelated preference".into();
        app.documents[0].state.ruler_update_requested.set(true);
        app.pending_naming_save_with(|_, _| panic!("no chooser"))
            .unwrap();
        assert!(app.naming_autosave_blocks_exit());
        let latest = crate::app_settings_document::RulerOptions {
            visibility: Visibility::Always,
            ..first
        };
        app.ruler_options.set(latest);
        app.documents[0].state.ruler_update_requested.set(true);
        finish_save(&mut app).unwrap(); // Discards only the superseded private stage.
        assert!(!profile.target().exists());
        assert!(app.naming_autosave_blocks_exit());
        app.pending_naming_save_with(|_, _| panic!("no chooser"))
            .unwrap();
        finish_save(&mut app).unwrap();
        assert!(!app.naming_autosave_blocks_exit());
        assert_eq!(app.naming_document.ruler_options().unwrap(), latest);
        assert_ne!(
            app.naming_document.naming().sticker_save_pattern,
            "unsaved unrelated preference"
        );
        assert_eq!(
            app.naming.borrow().sticker_save_pattern,
            "unsaved unrelated preference"
        );
        drop(app);
        let loaded = crate::desktop::settings_startup::resolve_in_profile(
            Some(&profile.target()),
            true,
            None,
        )
        .unwrap();
        let state = State::new(None, false).unwrap();
        loaded.install(&state).unwrap();
        assert_eq!(state.ruler_options.get(), latest);
        assert_eq!(state.canvas.borrow().ruler.list.options(), latest);
        assert!(state.canvas.borrow().ruler.list.marks.is_empty());
    });
}
struct Profile(PathBuf);
impl Profile {
    fn target(&self) -> PathBuf {
        self.0.join("app-settings.json")
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        if self.target().exists() {
            fs::remove_file(self.target()).unwrap();
        }
        if self.0.exists() {
            fs::remove_dir(&self.0).unwrap();
        }
    }
}
#[test]
fn first_manual_save_creates_profile_and_later_update_advances_it() {
    unsafe {
        let _environment = environment();
        let files = Files::new();
        let profile = Profile(files.0.join("new-profile"));
        let mut app = app();
        app.install_profile_target(Some(profile.target()));
        assert!(!profile.0.exists());
        app.naming.borrow_mut().sticker_save_pattern = "first".into();
        begin(&mut app).unwrap();
        finish_save(&mut app).unwrap();
        assert_eq!(app.naming_source.as_ref().unwrap().path(), profile.target());
        app.naming.borrow_mut().sticker_save_pattern = "second".into();
        begin(&mut app).unwrap();
        finish_save(&mut app).unwrap();
        let bytes = fs::read(profile.target()).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["fileNaming"]["stickerSavePattern"], "second");
        assert_eq!(value["schemaVersion"], 2);
    }
}
#[test]
fn opted_in_autosave_creates_only_after_change_and_preserves_concurrent_first_writer() {
    unsafe {
        let _environment = environment();
        for conflict in [false, true] {
            let files = Files::new();
            let profile = Profile(files.0.join("new-profile"));
            let mut app = app();
            app.install_profile_target(Some(profile.target()));
            toggle(&app);
            tick(&mut app).unwrap();
            assert!(!profile.0.exists());
            if conflict {
                fs::create_dir(&profile.0).unwrap();
                fs::write(profile.target(), b"other writer").unwrap();
            }
            app.naming.borrow_mut().sticker_save_pattern = "automatic-profile".into();
            let result = settle(&mut app);
            if conflict {
                assert!(result.is_err());
                assert!(!app.naming_autosave.get());
                assert_eq!(fs::read(profile.target()).unwrap(), b"other writer");
                assert!(app.naming_source.is_none());
            } else {
                result.unwrap();
                assert!(app.naming_source.is_some());
                assert!(profile.target().exists());
            }
        }
    }
}
