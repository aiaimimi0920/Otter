#![cfg(windows)]
//! Explicit configuration startup through the real EXE; use only synthetic documents in linshi, without reading user settings or taking real screenshots.
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output},
    time::Duration,
};
#[path = "../support/process.rs"]
mod process;
pub(super) struct Fixture(PathBuf);
impl Fixture {
    pub(super) fn new(settings: &[u8]) -> Self {
        let root = crate::test_temp_root();
        fs::create_dir_all(&root).unwrap();
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid().unwrap() };
        let path = root.join(format!("otter-settings-startup-{id:?}"));
        fs::create_dir(&path).unwrap();
        let fixture = Self(path);
        fixture.write("命名设置.json", settings);
        fixture.write("workspace.json", br#"{"stickers":[{"id":"one","x":10,"y":20,"w":200,"h":100}],"links":[],"otterNativeCoordinateSpace":{"version":1,"origin":[0,0],"scale":1}}"#);
        fixture
    }
    fn write(&self, name: &str, bytes: &[u8]) {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.0.join(name))
            .unwrap()
            .write_all(bytes)
            .unwrap();
    }
    pub(super) fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_otter-native"));
        command.current_dir(&self.0).args(args);
        command
    }
    fn run(&self, args: &[&str]) -> Output {
        process::run(&mut self.command(args), Duration::from_secs(30)).unwrap()
    }
    pub(super) fn unchanged_and_unlocked(&self, expected: &[u8]) {
        let source = self.0.join("命名设置.json");
        assert_eq!(fs::read(&source).unwrap(), expected);
        let moved = self.0.join("moved.json");
        fs::rename(&source, &moved).unwrap();
        fs::rename(&moved, &source).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let mut errors = Vec::new();
        for name in ["命名设置.json", "workspace.json"] {
            if let Err(error) = fs::remove_file(self.0.join(name)) {
                // A setup failure can leave only the first fixture file.
                if error.kind() != std::io::ErrorKind::NotFound {
                    errors.push(format!("{name}: {error}"));
                }
            }
        }
        if let Err(error) = fs::remove_dir(&self.0) {
            errors.push(format!("{}: {error}", self.0.display()));
        }
        if !errors.is_empty() {
            let message = errors.join("; ");
            if std::thread::panicking() {
                eprintln!("Settings startup fixture cleanup: {message}");
            } else {
                panic!("Settings startup fixture cleanup: {message}");
            }
        }
    }
}
pub(super) const CONFIG: &[u8] = br#"{"schemaVersion":2,"fileNaming":{"stickerSavePattern":"custom_{shortId}_{width}"},"cache":{"tempCacheMaxBytes":33554432,"tempCacheRetentionDays":0},"unknown":{"keep":true}}"#;
fn success(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn settings_survive_real_workspace_restore_with_relative_unicode_path() {
    let fixture = Fixture::new(CONFIG);
    for args in [
        vec![
            "--settings",
            "命名设置.json",
            "--session",
            "workspace.json",
            "--session-check",
        ],
        vec![
            "--session",
            "workspace.json",
            "--session-check",
            "--settings",
            "命名设置.json",
        ],
    ] {
        let text = success(&fixture.run(&args));
        assert!(
            text.contains("native-settings-restore: applied=true shared=true source-readonly=true")
        );
        assert!(text.contains("native-session-check: windows=1"));
        fixture.unchanged_and_unlocked(CONFIG);
    }
}

#[test]
fn invalid_settings_fail_before_window_or_capture_side_effects() {
    // Exercise each startup route and each rejection boundary once. Value
    // permutations belong to the document and policy tests, not the EXE.
    let oversized = vec![b' '; 1024 * 1024 + 1];
    for (mode, bytes, expected) in [
        (
            if cfg!(any(debug_assertions, feature = "smoke-test")) {
                "--smoke-test"
            } else {
                "--capture"
            },
            br#"{"schemaVersion":3}"#.as_slice(),
            "Invalid settings:",
        ),
        (
            "--capture",
            br#"{"cache":{"tempCacheRetentionDays":3651}}"#.as_slice(),
            "Invalid cache settings:",
        ),
        (
            "--capture-region",
            br#"{"cache":{"recycleBinMaxEntries":501}}"#.as_slice(),
            "Invalid recycle settings:",
        ),
        (
            "--capture",
            oversized.as_slice(),
            "Cannot read settings: Session file exceeds budget",
        ),
    ] {
        let fixture = Fixture::new(bytes);
        let output = fixture.run(&["--settings", "命名设置.json", mode]);
        assert_rejected(&output, mode, expected);
        fixture.unchanged_and_unlocked(bytes);
    }
}

fn assert_rejected(output: &Output, case: &str, expected: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{case}: {stderr}");
    assert!(output.stdout.is_empty(), "{case}: {:?}", output.stdout);
    assert!(stderr.contains(expected), "{case}: {stderr}");
}

#[test]
fn missing_file_and_duplicate_cli_options_are_not_silently_ignored() {
    let fixture = Fixture::new(CONFIG);
    let missing = fixture.run(&[
        "--settings",
        "missing.json",
        "--session",
        "workspace.json",
        "--session-check",
    ]);
    assert_rejected(&missing, "missing file", "Cannot read settings:");
    for (case, args, expected) in [
        (
            "duplicate",
            vec![
                "--settings",
                "命名设置.json",
                "--settings",
                "命名设置.json",
                "--smoke-test",
            ],
            "Duplicate startup path option",
        ),
        (
            "option instead of path",
            vec!["--settings", "--smoke-test"],
            "Startup option requires a path, not another option",
        ),
    ] {
        assert_rejected(&fixture.run(&args), case, expected);
    }
    fixture.unchanged_and_unlocked(CONFIG);
}
