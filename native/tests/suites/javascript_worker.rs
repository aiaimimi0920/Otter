//! Bare private product entry points cannot bypass the Job/pipe gate or mix in ordinary profile/UI arguments.
#![cfg(windows)]
use std::{process::Command, time::Duration};
#[path = "../support/process.rs"]
mod process;
#[test]
fn javascript_private_product_entry_requires_job_before_reading_input_or_profile() {
    let output = process::run(
        Command::new(env!("CARGO_BIN_EXE_otter-native")).arg("--native-javascript-worker"),
        Duration::from_secs(5),
    )
    .unwrap();
    assert!(!output.status.success());
    assert!(!String::from_utf8_lossy(&output.stdout).contains("native-smoke:"));
}
#[test]
fn javascript_private_product_mode_rejects_mixed_flags_without_creating_profile() {
    let id = unsafe { windows::Win32::System::Com::CoCreateGuid().unwrap() };
    let path = crate::test_temp_root().join(format!("otter-js-unused-profile-{id:?}"));
    assert!(!path.exists());
    for flag in [
        "--settings",
        "--smoke-test",
        "--native-svg-worker",
        "--native-javascript-worker",
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_otter-native"));
        command
            .args(["--native-javascript-worker", flag])
            .env("OTTER_NATIVE_PROFILE_DIR", &path);
        if flag == "--settings" {
            command.arg(path.join("settings.json"));
        }
        let output = process::run(&mut command, Duration::from_secs(5)).unwrap();
        assert!(!output.status.success(), "{flag}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("Invalid JavaScript Surface operation"),
            "{flag}: {stderr}"
        );
        assert!(output.stdout.is_empty(), "{flag}");
        assert!(!path.exists());
    }
}
