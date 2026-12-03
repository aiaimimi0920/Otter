//! Initial profile saving still uses no-overwrite publication; explicitly isolate the test directory and clean up known paths only.
use super::*;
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
