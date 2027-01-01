//! Disposable, locally signed payloads only. No publication source or network.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::signature::{Ed25519KeyPair, KeyPair};
use sha2::{Digest, Sha256};

struct Profile(PathBuf);

impl Profile {
    fn new() -> Self {
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap();
        let root = crate::temp_root::local_c_temp_root().join(format!("otter-orch-{id:?}"));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn store(&self) -> Store {
        Store::open(&self.0, &public()).unwrap()
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        let base = crate::temp_root::local_c_temp_root()
            .canonicalize()
            .unwrap();
        let root = self.0.canonicalize().unwrap();
        assert_eq!(root.parent(), Some(base.as_path()));
        assert_eq!(root.file_name(), self.0.file_name());
        fs::remove_dir_all(root).unwrap();
    }
}

fn key() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[48; 32]).unwrap()
}

fn public() -> String {
    STANDARD.encode(key().public_key().as_ref())
}

fn signed(version: &str, data: &[u8]) -> Manifest {
    let digest = format!("{:x}", Sha256::digest(data));
    let wire = serde_json::json!([
        "orch.loom-node.v1",
        "windows-x86_64",
        version,
        data.len(),
        digest
    ]);
    let signature = key().sign(wire.to_string().as_bytes());
    Manifest {
        protocol: "orch.loom-node.v1".into(),
        platform: "windows-x86_64".into(),
        version: version.into(),
        size: data.len() as u64,
        sha256: digest,
        signature: STANDARD.encode(signature),
    }
}

fn receive(store: &mut Store, version: &str, data: &[u8]) -> Package {
    let offer = signed(version, data);
    assert_eq!(store.begin(&offer), Ok(0));
    let next = store.append(0, &data[..1]).unwrap();
    assert_eq!(store.append(next, &data[1..]), Ok(offer.size));
    store.finish().unwrap()
}

#[test]
fn publisher_target_and_canonical_version_are_checked_before_receiving() {
    let profile = Profile::new();
    for key in [
        String::new(),
        STANDARD.encode([0; 32]),
        STANDARD.encode([1; 31]),
    ] {
        assert!(Store::open(&profile.0, &key).is_err());
    }
    assert!(!profile.0.join("orch-compute").exists());
    let mut store = profile.store();
    let offer = signed("1.9.0", b"node");
    for v in [
        "v1.2.3",
        "1.2",
        "01.1.2",
        "1.0.0+meta",
        "2.1.4-pre",
        "1.2.3.4",
        "1.1000000000.0",
        "1.2.+5",
    ] {
        assert!(store.begin(&signed(v, b"node")).is_err(), "{v}");
    }
    for (field, value) in [
        ("platform", serde_json::json!("linux-x86_64")),
        ("protocol", serde_json::json!("orch.otter-node.v1")),
        ("version", serde_json::json!("1.9.1")),
        ("sha256", serde_json::json!("a".repeat(64))),
        ("sha256", serde_json::json!("../file")),
        ("size", serde_json::json!(0)),
        ("size", serde_json::json!(67108865)),
        ("signature", serde_json::json!(STANDARD.encode([1; 64]))),
    ] {
        let mut wire = serde_json::to_value(&offer).unwrap();
        wire[field] = value;
        assert!(
            store.begin(&serde_json::from_value(wire).unwrap()).is_err(),
            "{field}"
        );
    }
    let mut wire = serde_json::to_value(&offer).unwrap();
    wire["url"] = serde_json::json!("https://invalid.example");
    assert!(serde_json::from_value::<Manifest>(wire).is_err());
    assert!(store.finish().is_err());
    assert_eq!(fs::read_dir(&store.root).unwrap().count(), 1);
}

#[test]
fn a_gap_truncation_digest_error_or_disconnect_never_publishes_a_prefix() {
    let profile = Profile::new();
    let mut store = profile.store();
    let offer = signed("1.0.0", b"abcd");
    assert_eq!(store.begin(&offer), Ok(0));
    assert_eq!(store.append(0, b"ab"), Ok(2));
    drop(store);
    let mut store = profile.store();
    for (offset, bytes) in [(0, &b""[..]), (1, b"cd"), (3, b"d"), (2, b"cde")] {
        assert_eq!(store.begin(&offer), Ok(0));
        store.append(0, b"ab").unwrap();
        assert!(store.append(offset, bytes).is_err());
        assert!(store.finish().is_err());
    }
    for data in [&b"abc"[..], b"abce"] {
        assert_eq!(store.begin(&offer), Ok(0));
        store.append(0, data).unwrap();
        assert!(store.finish().is_err());
        assert!(!store.path(&offer).exists());
        assert!(store.recover().unwrap().is_none());
    }
    assert_eq!(fs::read_dir(&store.root).unwrap().count(), 1);
    let pkg = receive(&mut store, "1.0.0", b"abcd");
    assert_eq!(fs::read(pkg.path()).unwrap(), b"abcd");
    assert!(store.recover().unwrap().is_none());
}

#[test]
fn restart_recovers_only_previous_healthy_bytes_without_lowering_the_floor() {
    let profile = Profile::new();
    let mut store = profile.store();
    assert!(Store::open(&profile.0, &public()).is_err());
    let first = receive(&mut store, "1.9.0", b"trusted");
    store.mark_good(&first).unwrap();
    let second = receive(&mut store, "1.10.0", b"candidate");
    drop(store);
    let mut store = profile.store();
    let saved = store.recover().unwrap().unwrap();
    assert_eq!(saved.manifest, first.manifest);
    assert_eq!(fs::read(saved.path()).unwrap(), b"trusted");
    store.mark_good(&saved).unwrap();
    assert_eq!(store.begin(&first.manifest), Err(ROLLBACK));
    assert_eq!(store.begin(&signed("1.10.0", b"other")), Err(ROLLBACK));
    assert_eq!(store.begin(&second.manifest), Ok(second.manifest.size));
    let hit = store.finish().unwrap();
    assert_eq!(hit.path(), second.path());
    store.mark_good(&hit).unwrap();
    assert_eq!(store.mark_good(&saved), Err(ROLLBACK));
    drop(store);
    assert_eq!(
        profile.store().recover().unwrap().unwrap().manifest,
        second.manifest
    );
}

#[test]
fn reject_aliases_corrupt_cache_and_untrusted_index_without_replacement() {
    let profile = Profile::new();
    let mut store = profile.store();
    let valid = receive(&mut store, "2.0.0", b"trusted");
    store.mark_good(&valid).unwrap();
    let path = valid.path().to_owned();
    assert!(fs::write(&path, b"changed").is_err());
    drop(valid);
    fs::write(&path, b"changed").unwrap();
    assert!(store.recover().is_err());
    assert_eq!(store.begin(&signed("2.0.0", b"trusted")), Err(DIGEST));
    assert_eq!(fs::read(&path).unwrap(), b"changed");
    let alias = signed("3.0.0", b"changed");
    fs::hard_link(&path, store.path(&alias)).unwrap();
    assert!(store.begin(&alias).is_err());
    let index = store.root.join("installed.json");
    drop(store);
    assert!(Store::open(&profile.0, &STANDARD.encode([3; 32])).is_err());
    fs::write(&index, b"{}").unwrap();
    assert!(Store::open(&profile.0, &public()).is_err());
    assert_eq!(fs::read(index).unwrap(), b"{}");
}
