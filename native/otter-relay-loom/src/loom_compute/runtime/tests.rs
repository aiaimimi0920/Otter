//! Exercise the receiver's update transitions with signed, inert bytes only.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{cell::Cell, path::PathBuf};

struct Cache {
    dir: PathBuf,
    publisher: String,
}

fn key() -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[31; 32]).unwrap()
}

impl Cache {
    fn new() -> Self {
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap();
        let dir = crate::temp_root::local_c_temp_root().join(format!("otter-upgrade-{id:?}"));
        fs::create_dir(&dir).unwrap();
        Self {
            dir,
            publisher: STANDARD.encode(key().public_key().as_ref()),
        }
    }

    fn store(&self) -> Store {
        Store::open(&self.dir, &self.publisher).unwrap()
    }

    fn offer(&self, n: u8) -> Manifest {
        let version = format!("1.0.{n}");
        let sha = format!("{:x}", Sha256::digest([n]));
        let payload = json!(["orch.loom-node.v1", "windows-x86_64", version, 1, sha]);
        serde_json::from_value(json!({
            "protocol":"orch.loom-node.v1", "platform":"windows-x86_64", "version":version,
            "size":1, "sha256":sha, "signature":STANDARD.encode(key().sign(payload.to_string().as_bytes()))
        })).unwrap()
    }

    fn cached(&self, store: &mut Store, n: u8) -> Package {
        store.begin(&self.offer(n)).unwrap();
        store.append(0, &[n]).unwrap();
        store.finish().unwrap()
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        let base = crate::temp_root::local_c_temp_root()
            .canonicalize()
            .unwrap();
        let dir = self.dir.canonicalize().unwrap();
        assert_eq!(dir.parent(), Some(base.as_path()));
        assert_eq!(dir.file_name(), self.dir.file_name());
        fs::remove_dir_all(dir).unwrap();
    }
}

fn reply(batch: &str) -> Reply {
    serde_json::from_value(json!({
        "protocol":"orch.otter.v1", "loomId":"loom", "deviceId":"device", "session":"session",
        "seq":1, "enabled":true, "batch":batch.repeat(32)
    }))
    .unwrap()
}

#[test]
fn restart_on_package_error_recovers_last_healthy_version_without_lowering_floor() {
    let cache = Cache::new();
    let mut store = cache.store();
    let healthy = cache.cached(&mut store, 1);
    store.mark_good(&healthy).unwrap();
    cache.cached(&mut store, 2);
    drop(store);
    let mut runtime = Runtime::default();
    let mut failed = reply("a");
    failed.package_error = Some("orch_cache_unavailable".into());
    runtime.select_batch(&mut failed);
    let error = runtime
        .receive(&cache.dir, &cache.publisher, failed, &|| Ok(()))
        .err()
        .unwrap();
    assert_eq!(error, "orch_package_unavailable");
    let old = runtime.rollback(error, &|| Ok(())).unwrap().unwrap();
    assert_eq!(old.manifest, healthy.manifest);
    assert_eq!(
        runtime.store.as_mut().unwrap().begin(&old.manifest),
        Err("orch_package_rollback")
    );
    let mut available = reply("a");
    available.manifest = Some(cache.offer(2));
    runtime.select_batch(&mut available);
    let fresh = runtime
        .receive(&cache.dir, &cache.publisher, available, &|| Ok(()))
        .unwrap()
        .unwrap();
    assert_eq!(fresh.manifest, cache.offer(2));
}

#[test]
fn superseded_candidate_cannot_start_on_a_late_idle_receipt() {
    let cache = Cache::new();
    let mut store = cache.store();
    let staged = cache.cached(&mut store, 2);
    let mut runtime = Runtime {
        store: Some(store),
        batch: Some("a".repeat(32)),
        upgrade: Some(staged),
        drain: Some(Instant::now()),
        ready: true,
        ..Default::default()
    };
    let mut next = reply("b");
    next.chunk = Some(crate::loom_compute::wire::Chunk {
        offset: 384 * 1024,
        data: "AA==".into(),
    });
    runtime.select_batch(&mut next);
    assert!(next.chunk.is_none());
    assert!(runtime.upgrade.is_none());
    assert!(runtime.drain.is_some());
    runtime.drained();
    assert!(runtime.reset && !runtime.ready);
    assert!(runtime
        .receive(&cache.dir, &cache.publisher, next, &|| Ok(()))
        .unwrap()
        .is_none());
    let mut fresh = reply("b");
    fresh.manifest = Some(cache.offer(3));
    runtime.select_batch(&mut fresh);
    assert!(runtime
        .receive(&cache.dir, &cache.publisher, fresh, &|| Ok(()))
        .unwrap()
        .is_none());
    assert_eq!(runtime.pending, Some((cache.offer(3), 0)));
}

#[test]
fn revoke_after_last_chunk_never_publishes_a_candidate() {
    let cache = Cache::new();
    let mut runtime = Runtime::default();
    let mut offer = reply("a");
    offer.manifest = Some(cache.offer(1));
    runtime.select_batch(&mut offer);
    assert!(runtime
        .receive(&cache.dir, &cache.publisher, offer, &|| Ok(()))
        .unwrap()
        .is_none());
    let mut last = reply("a");
    last.manifest = Some(cache.offer(1));
    last.chunk = Some(crate::loom_compute::wire::Chunk {
        offset: 0,
        data: STANDARD.encode([1]),
    });
    let checks = Cell::new(0);
    let result = runtime.receive(&cache.dir, &cache.publisher, last, &|| {
        checks.set(checks.get() + 1);
        if checks.get() >= 3 {
            Err(INACTIVE)
        } else {
            Ok(())
        }
    });
    assert_eq!(result.err(), Some(INACTIVE));
    drop(runtime);
    assert_eq!(
        fs::read_dir(cache.dir.join("orch-compute"))
            .unwrap()
            .count(),
        1
    );
    assert!(cache.store().recover().unwrap().is_none());
}

#[test]
fn transient_retries_are_bounded_per_batch_and_never_retry_rejected_bytes() {
    let mut runtime = Runtime::default();
    runtime.select_batch(&mut reply("a"));
    for retry in [true, true, false] {
        runtime.record_failure("orch_cache_unavailable");
        assert_eq!(runtime.retry_at.is_some(), retry);
        runtime.select_batch(&mut reply("a"));
    }
    runtime.select_batch(&mut reply("b"));
    assert!(runtime.failure.is_none());
    assert_eq!(runtime.retries, 0);
    for code in [
        "orch_package_signature_invalid",
        "orch_package_digest_invalid",
        "orch_package_rollback",
        "orch_package_unavailable",
        "orch_node_write_failed",
    ] {
        runtime.record_failure(code);
        assert!(runtime.retry_at.is_none(), "{code}");
    }
}

#[test]
fn cache_lock_contention_can_recover_without_a_new_loom_batch() {
    let cache = Cache::new();
    let lock = cache.store();
    let mut runtime = Runtime::default();
    let offer = || {
        let mut r = reply("a");
        r.manifest = Some(cache.offer(1));
        r
    };
    runtime.select_batch(&mut offer());
    let why = runtime
        .receive(&cache.dir, &cache.publisher, offer(), &|| Ok(()))
        .err()
        .unwrap();
    assert_eq!(why, "orch_cache_unavailable");
    assert!(runtime.rollback(why, &|| Ok(())).unwrap().is_none());
    drop(lock);
    assert!(runtime.retry_at.is_some());
    runtime.retry_at = Some(Instant::now());
    runtime.select_batch(&mut offer());
    assert!(runtime
        .receive(&cache.dir, &cache.publisher, offer(), &|| Ok(()))
        .unwrap()
        .is_none());
    assert_eq!(runtime.pending, Some((cache.offer(1), 0)));
    assert!(runtime.failure.is_none());
}
