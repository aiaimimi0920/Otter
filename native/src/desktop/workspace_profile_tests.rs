//! Exclusive linshi directories only; leases remain safe across cross-process failures and abnormal exits.
use super::*;
use crate::test_process as process;
use std::{process::Command, time::Duration};
fn root_dir() -> PathBuf {
    crate::test_temp_root().join("otter-workspace-profile-tests")
}
pub(super) struct Directory(pub PathBuf);
impl Directory {
    pub(super) fn new() -> Self {
        let base = root_dir();
        std::fs::create_dir_all(&base).unwrap();
        let path = base.join(format!("{:?}", unsafe {
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        }));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        assert_eq!(self.0.parent(), Some(root_dir().as_path()));
        // Delete only ordinary files in this run's GUID directory; no reparse-point following or recursive cleanup.
        for entry in std::fs::read_dir(&self.0).unwrap().flatten() {
            if entry.file_type().unwrap().is_file() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}
#[test]
#[ignore = "child entry invoked by lease_is_exclusive_across_processes_and_released_after_abrupt_exit"]
fn lease_probe() {
    let root = std::env::var_os("OTTER_NATIVE_WORKSPACE_LEASE_TEST").expect("lease fixture root");
    let root = PathBuf::from(root);
    let base = root_dir();
    assert!(root.starts_with(&base) && root.parent() == Some(base.as_path()));
    let result = Profile::open(&root);
    if std::env::var_os("OTTER_NATIVE_WORKSPACE_LEASE_EXIT").is_some() {
        let _profile = result.unwrap();
        std::process::exit(81); // Skip Drop to verify actual OS handle reclamation.
    }
    assert_eq!(
        result.err().expect("exclusive lease").raw_os_error(),
        Some(windows::Win32::Foundation::ERROR_SHARING_VIOLATION.0 as i32)
    );
}
#[test]
fn lease_is_exclusive_across_processes_and_released_after_abrupt_exit() {
    let directory = Directory::new();
    let profile = Profile::open(&directory.0).unwrap();
    assert!(!profile.restore);
    assert!(Profile::open(&directory.0).is_err());
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            "desktop::workspace_profile::tests::lease_probe",
            "--nocapture",
        ])
        .env("OTTER_NATIVE_WORKSPACE_LEASE_TEST", &directory.0);
    let output = process::run(&mut command, Duration::from_secs(15)).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(std::fs::rename(&directory.0, directory.0.with_extension("moved")).is_err());
    assert!(std::fs::rename(
        directory.0.join("workspace.lock"),
        directory.0.join("other.lock")
    )
    .is_err());
    drop(profile);
    command.env("OTTER_NATIVE_WORKSPACE_LEASE_EXIT", "1");
    assert_eq!(
        process::run(&mut command, Duration::from_secs(15))
            .unwrap()
            .status
            .code(),
        Some(81)
    );
    assert!(Profile::open(&directory.0).is_ok());
}
#[test]
fn hardlinked_lock_is_rejected_without_touching_the_other_name() {
    let directory = Directory::new();
    let sentinel = directory.0.join("sentinel");
    let lock = directory.0.join("workspace.lock");
    std::fs::write(&sentinel, b"keep").unwrap();
    std::fs::hard_link(&sentinel, &lock).unwrap();
    let error = Profile::open(&directory.0).err().expect("aliased lock");
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep");
    assert_eq!(std::fs::read(&lock).unwrap(), b"keep");
    std::fs::remove_file(lock).unwrap();
    assert!(Profile::open(&directory.0).is_ok());
}
#[test]
fn file_roots_and_parent_components_are_rejected_and_unique_recovery_is_found() {
    let directory = Directory::new();
    let sentinel = directory.0.join("sentinel");
    std::fs::write(&sentinel, b"keep").unwrap();
    assert!(Profile::open(&sentinel).is_err());
    assert!(Profile::open(&directory.0.join("..")).is_err());
    let recovery = directory
        .0
        .join("workspace.json.otter-recovery-00000000-0000-0000-0000-000000000001.json");
    std::fs::write(&recovery, b"keep").unwrap();
    let profile = Profile::open(&directory.0).unwrap();
    assert!(profile.restore);
    assert!(!profile.path.exists());
    assert_eq!(std::fs::read(recovery).unwrap(), b"keep");
}
