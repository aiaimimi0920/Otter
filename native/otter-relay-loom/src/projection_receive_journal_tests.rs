//! Write-ahead intents use exclusive linshi directories only; retain both success/failure artifacts, without real-profile reads/deletion.
#![cfg_attr(not(test), allow(unused_imports, dead_code))]
use super::*;

#[path = "projection_receive_cleanup_tests.rs"]
mod cleanup;
use serde_json::{json, Value};
pub struct Directory(pub PathBuf);
fn root_dir() -> PathBuf {
    crate::test_temp_root().join("otter-receive-journal-tests")
}
impl Directory {
    pub fn new() -> Self {
        let root = root_dir();
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join(format!("{:?}", unsafe {
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        }));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
    pub fn path(&self) -> PathBuf {
        self.0.join("projection-receive.json")
    }
}
fn invitation(index: usize) -> Invitation {
    let mut value = crate::projection_delivery::tests::invitation("https://loom.example", false);
    value["envelope"]["projectionId"] = format!("projection:{index:032x}").into();
    Inbox::parse(
        &serde_json::to_vec(&json!({"invitations":[value]})).unwrap(),
        "https://loom.example",
    )
    .unwrap()
    .into_entries()
    .pop()
    .unwrap()
}
use crate::projection_delivery::Inbox;
#[cfg(test)]
#[test]
fn read_keeps_compact_baselines_and_rejects_size_drift() {
    let directory = Directory::new();
    let path = directory.path();
    assert!(read(&path).unwrap().is_none());
    let record = br#"{"version":1,"entries":[]}"#;
    std::fs::write(&path, record).unwrap();
    let store = Store::open(&directory.0).unwrap();
    let state = store.0.state.lock().unwrap();
    let original = state.original.as_ref().unwrap();
    assert_eq!(&**original, record);
    assert!(original.is_compact());

    assert_eq!(read_sized(&b"abc"[..], 4).err(), Some(Error::Changed));
    assert_eq!(read_sized(&b"abc"[..], 2).err(), Some(Error::Changed));
    let max = vec![1; MAX_BYTES + 1];
    assert!(read_sized(&max[..MAX_BYTES], MAX_BYTES as u64)
        .unwrap()
        .is_compact());
    assert_eq!(
        read_sized(&max[..], MAX_BYTES as u64).err(),
        Some(Error::Limit)
    );
    assert_eq!(
        read_sized(&max[..], max.len() as u64).err(),
        Some(Error::Limit)
    );
}
#[cfg(test)]
#[test]
fn begin_is_durable_idempotent_across_restart_and_tickets_share_one_store() {
    let directory = Directory::new();
    let store = Store::open(&directory.0).unwrap();
    let first = store.begin(&invitation(1), "device-1").unwrap();
    let original = std::fs::read(directory.path()).unwrap();
    let mut newer = invitation(1);
    newer.revision = 10;
    newer.digest = "c".repeat(64);
    let retry = store.clone().begin(&newer, "device-1").unwrap();
    assert_eq!(retry.invitation().revision(), 4);
    assert_eq!(retry.invitation().digest(), "b".repeat(64));
    assert_eq!(std::fs::read(directory.path()).unwrap(), original);
    let second = store.clone().begin(&invitation(2), "device-1").unwrap();
    assert_eq!(store.pending().unwrap().len(), 2);
    assert_eq!(Store::open(&directory.0).err(), Some(Error::Lock));
    assert!(!format!("{first:?}").contains(&"s".repeat(86)));
    drop((store, first, retry, second));
    let restarted = Store::open(&directory.0).unwrap();
    let pending = restarted.pending().unwrap();
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0].device(), "device-1");
    assert_eq!(pending[0].unit(), format!("delivery-{:032x}", 1));
    let bytes = std::fs::read(directory.path()).unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    for forbidden in ["fixture-secret", "token", "imageBase64", "pixels"] {
        assert!(!text.contains(forbidden));
    }
    assert!(!bytes.starts_with(&[239, 187, 191]));
}
#[cfg(test)]
#[test]
fn retire_commits_removal_and_dropped_ticket_does_not_change_disk() {
    let directory = Directory::new();
    let store = Store::open(&directory.0).unwrap();
    let ticket = store.begin(&invitation(1), "device-1").unwrap();
    let original = std::fs::read(directory.path()).unwrap();
    drop(ticket);
    assert_eq!(std::fs::read(directory.path()).unwrap(), original);
    store.pending().unwrap().pop().unwrap().retire().unwrap();
    assert!(store.pending().unwrap().is_empty());
    drop(store);
    assert!(Store::open(&directory.0)
        .unwrap()
        .pending()
        .unwrap()
        .is_empty());
}
#[cfg(test)]
#[test]
fn external_modification_blocks_new_intent_retry_and_retirement_without_overwriting() {
    for mutation in [
        b"external writer".as_slice(),
        br#"{"version":1,"entries":[]}"#.as_slice(),
    ] {
        let directory = Directory::new();
        let store = Store::open(&directory.0).unwrap();
        let ticket = store.begin(&invitation(1), "device-1").unwrap();
        std::fs::write(directory.path(), mutation).unwrap();
        assert_eq!(
            store.begin(&invitation(1), "device-1").err(),
            Some(Error::Changed)
        );
        assert_eq!(
            store.begin(&invitation(2), "device-1").err(),
            Some(Error::Changed)
        );
        assert_eq!(ticket.retire(), Err(Error::Changed));
        assert_eq!(std::fs::read(directory.path()).unwrap(), mutation);
    }
}
#[cfg(test)]
#[test]
fn same_key_cannot_change_device_or_envelope_and_full_queue_is_preserved() {
    let directory = Directory::new();
    let entries = (0..MAX_ENTRIES)
        .map(|i| Record::new(&invitation(i), "device-1").unwrap())
        .collect();
    let bytes = serde_json::to_vec(&Document::new(entries)).unwrap();
    std::fs::write(directory.path(), &bytes).unwrap();
    let store = Store::open(&directory.0).unwrap();
    assert_eq!(
        store.begin(&invitation(MAX_ENTRIES), "device-1").err(),
        Some(Error::Limit)
    );
    assert_eq!(
        store.begin(&invitation(1), "device-2").err(),
        Some(Error::Changed)
    );
    let mut changed = invitation(1);
    let mut envelope = serde_json::to_value(changed.envelope()).unwrap();
    envelope["nonce"] = "3".repeat(32).into();
    changed.envelope = serde_json::from_value(envelope).unwrap();
    assert_eq!(
        store.begin(&changed, "device-1").err(),
        Some(Error::Changed)
    );
    assert_eq!(std::fs::read(directory.path()).unwrap(), bytes);
    assert_eq!(store.pending().unwrap().len(), MAX_ENTRIES);
}
#[cfg(test)]
#[test]
fn roots_leases_and_ancestors_are_pinned_without_truncating_files() {
    let directory = Directory::new();
    assert_eq!(Store::open(Path::new("relative")).err(), Some(Error::Path));
    assert_eq!(
        Store::open(&directory.0.join("..")).err(),
        Some(Error::Path)
    );
    let sentinel = directory.0.join("keep");
    std::fs::write(&sentinel, b"keep").unwrap();
    assert_eq!(Store::open(&sentinel).err(), Some(Error::Path));
    let store = Store::open(&directory.0).unwrap();
    assert!(std::fs::rename(&directory.0, directory.0.with_extension("moved")).is_err());
    assert!(std::fs::rename(
        directory.0.join("projection-receive.lock"),
        directory.0.join("other.lock")
    )
    .is_err());
    assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep");
    drop(store);
}
#[cfg(test)]
#[test]
fn unique_valid_recovery_is_restored_without_deleting_it_and_ambiguity_fails_closed() {
    let directory = Directory::new();
    let bytes = serde_json::to_vec(&Document::new(vec![Record::new(
        &invitation(1),
        "device-1",
    )
    .unwrap()]))
    .unwrap();
    let recovery = directory
        .0
        .join("projection-receive.json.otter-recovery-00000000-0000-0000-0000-000000000001.json");
    std::fs::write(&recovery, &bytes).unwrap();
    let store = Store::open(&directory.0).unwrap();
    assert_eq!(store.pending().unwrap().len(), 1);
    assert_eq!(std::fs::read(directory.path()).unwrap(), bytes);
    assert_eq!(std::fs::read(&recovery).unwrap(), bytes);
    drop(store);
    // Simulate missing canonical paths; reject two recognizable copies rather than guess newest or fall back to empty.
    std::fs::remove_file(directory.path()).unwrap();
    let other = directory
        .0
        .join("projection-receive.json.otter-recovery-00000000-0000-0000-0000-000000000002.json");
    std::fs::write(&other, &bytes).unwrap();
    assert_eq!(Store::open(&directory.0).err(), Some(Error::Read));
    assert!(!directory.path().exists());
    assert_eq!(std::fs::read(recovery).unwrap(), bytes);
    assert_eq!(std::fs::read(other).unwrap(), bytes);
}
#[cfg(test)]
#[test]
fn invalid_oversized_or_directory_documents_never_become_an_empty_queue() {
    for bytes in [
        br#"{"version":2,"entries":[]}"#.to_vec(),
        vec![b' '; MAX_BYTES + 1],
        b"broken".to_vec(),
    ] {
        let directory = Directory::new();
        std::fs::write(directory.path(), &bytes).unwrap();
        assert!(Store::open(&directory.0).is_err());
        assert_eq!(std::fs::read(directory.path()).unwrap(), bytes);
    }
    let directory = Directory::new();
    std::fs::create_dir(directory.path()).unwrap();
    assert!(Store::open(&directory.0).is_err());
}
#[cfg(test)]
#[test]
fn malformed_duplicate_and_unknown_record_fields_are_rejected_as_a_whole() {
    let good = serde_json::to_value(Document::new(vec![
        Record::new(&invitation(1), "device-1").unwrap()
    ]))
    .unwrap();
    for (key, value) in [
        ("intentId", json!("bad")),
        ("device", json!("../bad device")),
        ("unit", json!("unit-other")),
        ("expectedRevision", json!(0)),
        ("expectedDigest", json!("bad")),
        ("token", json!("never")),
    ] {
        let mut bad = good.clone();
        bad["entries"][0][key] = value;
        assert!(
            Document::decode(&serde_json::to_vec(&bad).unwrap()).is_err(),
            "{key}"
        );
    }
    let mut duplicated = good.clone();
    duplicated["entries"]
        .as_array_mut()
        .unwrap()
        .push(good["entries"][0].clone());
    assert!(Document::decode(&serde_json::to_vec(&duplicated).unwrap()).is_err());
    let mut wrong = good;
    wrong["extra"] = Value::Bool(true);
    assert!(Document::decode(&serde_json::to_vec(&wrong).unwrap()).is_err());
    assert!(Document::decode(br#"{"version":1,"version":1,"entries":[]}"#).is_err());
}
#[cfg(test)]
#[test]
fn committed_recovery_warning_keeps_the_new_baseline_and_does_not_claim_rollback() {
    let document = Document::new(vec![Record::new(&invitation(1), "device-1").unwrap()]);
    let bytes = crate::session_write::encode_bounded(&document, &AtomicBool::new(false)).unwrap();
    let mut state = State {
        original: None,
        entries: Vec::new(),
    };
    assert_eq!(
        state.published(bytes.clone(), document, true),
        Err(Error::RecoveryRetained)
    );
    assert!(state.original.as_ref().unwrap() == &bytes);
    assert_eq!(state.entries.len(), 1);
    assert_eq!(state.entries[0].unit, format!("delivery-{:032x}", 1));
}
#[cfg(test)]
#[test]
#[ignore = "child entry for the receive journal lease test"]
fn lease_process_probe() {
    let root = PathBuf::from(
        std::env::var_os("OTTER_NATIVE_RECEIVE_JOURNAL_LEASE_TEST").expect("lease fixture root"),
    );
    assert_eq!(root.parent(), Some(root_dir().as_path()));
    if std::env::var_os("OTTER_NATIVE_RECEIVE_JOURNAL_EXIT_TEST").is_some() {
        let store = Store::open(&root).unwrap();
        store.begin(&invitation(1), "device-1").unwrap();
        std::process::exit(81); // Intentionally bypass all Drop; real OS handle reclamation occurs, but persistent intent still needs recovery.
    }
    assert_eq!(Store::open(&root).err(), Some(Error::Lock));
    std::process::exit(82);
}
#[cfg(test)]
#[test]
fn process_exclusivity_and_abrupt_exit_preserve_the_durable_intent() {
    use std::{process::Command, time::Duration};
    let directory = Directory::new();
    let store = Store::open(&directory.0).unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            "projection_delivery::journal::tests::lease_process_probe",
            "--nocapture",
        ])
        .env("OTTER_NATIVE_RECEIVE_JOURNAL_LEASE_TEST", &directory.0)
        .env_remove("OTTER_NATIVE_RECEIVE_JOURNAL_EXIT_TEST");
    assert_eq!(
        crate::test_process::run(&mut command, Duration::from_secs(15))
            .unwrap()
            .status
            .code(),
        Some(82)
    );
    drop(store);
    command.env("OTTER_NATIVE_RECEIVE_JOURNAL_EXIT_TEST", "1");
    assert_eq!(
        crate::test_process::run(&mut command, Duration::from_secs(15))
            .unwrap()
            .status
            .code(),
        Some(81)
    );
    let pending = Store::open(&directory.0).unwrap().pending().unwrap();
    let [ticket] = pending.as_slice() else {
        panic!("expected one recovered intent, got {}", pending.len());
    };
    let expected = invitation(1);
    assert_eq!(ticket.unit(), "delivery-00000000000000000000000000000001");
    assert_eq!(ticket.device(), "device-1");
    assert_eq!(ticket.envelope(), expected.envelope());
    assert_eq!(ticket.invitation().digest(), expected.digest());
    assert_eq!(ticket.invitation().revision(), expected.revision());
}
