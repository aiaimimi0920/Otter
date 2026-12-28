//! Profile-aware language startup reads only the explicitly isolated profile and never migrates it.
use crate::{desktop::settings_startup, display_language::DisplayLanguage, ui_text};
use std::{fs, path::PathBuf};

struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid().unwrap() };
        let path = crate::test_temp_root().join(format!("otter-language-startup-{id:?}"));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn settings(&self) -> PathBuf {
        self.0.join("app-settings.json")
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        if self.settings().exists() {
            fs::remove_file(self.settings()).unwrap();
        }
        fs::remove_dir(&self.0).unwrap();
    }
}

#[test]
fn isolated_profile_loads_english_and_legacy_chinese_without_rewriting_settings() {
    let profile = Profile::new();
    let loaded = settings_startup::resolve_in_profile(None, false, Some(&profile.0)).unwrap();
    assert!(loaded.source.is_none());
    loaded.install_startup_ui().unwrap();
    assert_eq!(ui_text::current_language(), DisplayLanguage::English);
    assert!(!profile.settings().exists());
    for (bytes, expected) in [
        (
            br#"{"schemaVersion":2,"displayLanguage":"en"}"#.as_slice(),
            DisplayLanguage::English,
        ),
        (
            br#"{"schemaVersion":2}"#.as_slice(),
            DisplayLanguage::SimplifiedChinese,
        ),
        (
            br#"{"schemaVersion":2,"displayLanguage":"zh-CN"}"#.as_slice(),
            DisplayLanguage::SimplifiedChinese,
        ),
    ] {
        fs::write(profile.settings(), bytes).unwrap();
        let loaded = settings_startup::resolve_in_profile(None, false, Some(&profile.0)).unwrap();
        assert_eq!(loaded.source.as_ref().unwrap().path(), profile.settings());
        loaded.install_startup_ui().unwrap();
        assert_eq!(ui_text::current_language(), expected);
        assert_eq!(fs::read(profile.settings()).unwrap(), bytes);
    }
    fs::write(
        profile.settings(),
        br#"{"schemaVersion":2,"displayLanguage":"fr"}"#,
    )
    .unwrap();
    assert!(settings_startup::resolve_in_profile(None, false, Some(&profile.0)).is_err());
    assert_eq!(
        ui_text::current_language(),
        DisplayLanguage::SimplifiedChinese
    );
}

#[test]
fn early_ui_uses_the_selected_profile_without_opening_a_workspace() {
    use crate::desktop::{preferences_dialog::graphite::resolve, strip_theme};
    use neuro_mini_ui::theme::{Graphite, Preference};
    let profile = Profile::new();
    for (name, expected) in [
        ("light", Graphite::Light),
        ("dark", Graphite::Dark),
        ("system", resolve(Preference::System)),
        ("light", Graphite::Light),
    ] {
        let data = format!(r#"{{"schemaVersion":2,"uiTheme":"{name}"}}"#);
        fs::write(profile.settings(), &data).unwrap();
        let loaded = settings_startup::resolve_in_profile(None, false, Some(&profile.0)).unwrap();
        loaded.install_startup_ui().unwrap();
        strip_theme::system_changed();
        assert_eq!(strip_theme::current(), expected, "{name}");
        assert_eq!(fs::read(profile.settings()).unwrap(), data.as_bytes());
    }
    let bad = br#"{"schemaVersion":2,"uiTheme":"other"}"#;
    fs::write(profile.settings(), bad).unwrap();
    assert!(settings_startup::resolve_in_profile(None, false, Some(&profile.0)).is_err());
    assert_eq!(strip_theme::current(), Graphite::Light);
    assert_eq!(fs::read(profile.settings()).unwrap(), bad);
    strip_theme::publish(Preference::Dark);
}
