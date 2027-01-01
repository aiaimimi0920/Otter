use super::*;
use crate::{
    device_identity::Identity, device_request_cancel::Cancel, device_session_attempt::Attempt,
    device_session_client::Client, live_relay_http::Control,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::json;
use std::{fs, sync::atomic::AtomicBool, time::Instant};

mod paired;

#[test]
fn no_unbound_reply_or_publisher_fallback() {
    let poll = wire::Poll {
        protocol: "orch.otter.v1",
        device_id: "device",
        loom_id: "loom",
        platform: "windows-x86_64",
        machine: "local",
        session: "session",
        seq: 31,
        grant_id: None,
        status: "preparing",
        version: None,
        herdr: false,
        code: None,
        frame: None,
        reset: false,
        sha256: None,
        offset: None,
    };
    let reply = json!({"protocol":"orch.otter.v1","deviceId":"device","loomId":"loom","seq":31,"session":"session","enabled":false});
    assert!(!poll.parse(reply.to_string().as_bytes()).unwrap().enabled);
    for (key, value) in [
        ("deviceId", json!("other")),
        ("loomId", json!("other")),
        ("session", json!("stale")),
        ("seq", json!(30)),
        ("url", json!("https://example.invalid")),
        ("publisher", json!("untrusted")),
        ("enabled", json!(true)),
    ] {
        let mut bad = reply.clone();
        bad[key] = value;
        assert!(poll.parse(bad.to_string().as_bytes()).is_err());
    }
}

#[test]
fn local_machine_guard_scoped_to_loom() {
    let a = wire::machine("a").unwrap();
    assert_eq!(a.len(), 64);
    assert_eq!(a, wire::machine("a").unwrap());
    assert_ne!(a, wire::machine("b").unwrap());
}

#[test]
fn compute_transport_rejects_public_and_mapped_public_addresses() {
    for ip in [
        "127.0.0.1",
        "192.168.7.2",
        "10.9.1.2",
        "172.21.1.1",
        "::1",
        "fe80::7",
        "fd30::1",
        "::ffff:10.2.3.4",
    ] {
        assert!(lan_address(ip.parse().unwrap()), "{ip}");
    }
    for ip in [
        "0.0.0.0",
        "192.0.2.1",
        "::ffff:192.0.2.1",
        "2001:db8::1",
        "::",
    ] {
        assert!(!lan_address(ip.parse().unwrap()), "{ip}");
    }
}

#[test]
fn device_lease_changes_only_between_polls_and_cannot_revive_a_stopped_worker() {
    use crate::device_authorization_owner::Owner;
    let origin = "https://loom.example";
    let mut owner = Owner::new();
    let mut install = |device: &str, expiry| {
        let mut actor = Identity::generate().unwrap();
        actor.bind(device).unwrap();
        let session = Attempt::new(&actor, origin)
            .unwrap()
            .challenge(
                200,
                json!({"deviceId":device,"challengeId":"id","challenge":"value"})
                    .to_string()
                    .as_bytes(),
            )
            .unwrap()
            .finish(
                200,
                json!({"deviceId":device,"token":"test-only","expiresAtMs":expiry})
                    .to_string()
                    .as_bytes(),
                1,
            )
            .unwrap();
        owner.install(origin, session, 1).unwrap();
        owner.lease(origin, 1).unwrap()
    };
    let base = 9_000_000_000_000u64;
    let chain = leases::Chain::new(install("device:one", base));
    let first = chain.current(origin).unwrap();
    assert!(!chain.renew(install("device:two", base + 2)));
    assert!(!chain.renew(install("device:one", base - 1)));
    assert!(chain.renew(install("device:one", base + 1)));
    assert!(!first.is_revoked());
    drop(first);
    let second = chain.current(origin).unwrap();
    assert_eq!(second.expires_at_ms(), base + 1);
    assert!(chain.renew(install("device:one", base + 2)));
    chain.revoke();
    assert!(second.is_revoked());
    assert!(!chain.renew(install("device:one", base + 3)));
    assert!(chain.current(origin).is_err());
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Fixture {
    profile: PathBuf,
    projects: PathBuf,
    loom_id: String,
    device_id: String,
    token: String,
    origin: String,
    ca: String,
    machine: String,
    publisher: String,
    stop: PathBuf,
    interrupt: bool,
    herdr_config: Option<PathBuf>,
}

// The JS fixture issues a real short-lived Device session, and owns the
// loopback-only test CA, the process tree and the disposable profiles. Only the
// duplicate-capacity discriminator differs across the two same-PC receivers.
#[test]
#[ignore = "requires isolated Orchestrator/Loom smoke harness"]
fn joint_real_loom() {
    let path = PathBuf::from(std::env::var_os("OTTER_COMPUTE_JOINT_INPUT").unwrap());
    let dir = path.parent().unwrap().canonicalize().unwrap();
    let f: Fixture = crate::json_utf8::from_slice(&fs::read(&path).unwrap()).unwrap();
    for local in [&f.profile, &f.projects, f.stop.parent().unwrap()] {
        assert!(local.canonicalize().unwrap().starts_with(&dir));
    }
    let url = url::Url::parse(&f.origin).unwrap();
    assert_eq!(url.scheme(), "https");
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(rustls::pki_types::CertificateDer::from(
            STANDARD.decode(&f.ca).unwrap(),
        ))
        .unwrap();
    let client = Client::new(
        &f.origin,
        roots,
        vec![format!("127.0.0.1:{}", url.port().unwrap())
            .parse()
            .unwrap()],
    )
    .unwrap();
    let mut actor = Identity::generate().unwrap();
    actor.bind(&f.device_id).unwrap();
    let session = Attempt::new(&actor, &f.origin)
        .unwrap()
        .challenge(
            200,
            json!({"deviceId":f.device_id,"challengeId":"id","challenge":"value"})
                .to_string()
                .as_bytes(),
        )
        .unwrap()
        .finish(
            200,
            json!({"deviceId":f.device_id,"token":f.token,"expiresAtMs":9_000_000_000_000u64})
                .to_string()
                .as_bytes(),
            0,
        )
        .unwrap();
    let cancel = Cancel::new();
    let control = Control::new(&client, &session, &cancel);
    let scope = consent::Scope {
        origin: f.origin.clone(),
        loom_id: f.loom_id.clone(),
        device_id: f.device_id.clone(),
    };
    let apply =
        |choice| consent::apply(&f.profile, &scope, choice, &AtomicBool::new(false)).unwrap();
    if apply(None).is_none() {
        apply(Some(consent::Choice::Projects(f.projects.clone())));
    }
    if f.herdr_config.is_some() {
        apply(Some(consent::Choice::Herdr {
            projects: f.projects.clone(),
            config: f.herdr_config,
        }));
    }
    let grant = apply(None).unwrap();
    let target = runtime::Target {
        profile: &f.profile,
        grant: &grant,
        loom: &f.loom_id,
        device: &f.device_id,
        machine: &f.machine,
        publisher: &f.publisher,
    };
    let start = Instant::now();
    let mut cut = false;
    let valid = || {
        if f.stop.exists() {
            Err(INACTIVE)
        } else {
            Ok(())
        }
    };
    while valid().is_ok() {
        assert!(start.elapsed() < Duration::from_secs(600));
        let result = target.run(&valid, &|_| {}, std::thread::sleep, |body| {
            let reply = control
                .orch_compute(body)
                .map_err(|_| "orch_test_http_failed")?;
            if f.interrupt && !cut && reply.windows(7).any(|w| w == b"\"chunk\"") {
                let value: serde_json::Value = crate::json_utf8::from_slice(&reply).unwrap();
                if value["chunk"]["offset"].as_u64().is_some_and(|n| n > 0) {
                    cut = true;
                    assert!(!fs::read_dir(f.profile.join("orch-compute"))
                        .unwrap()
                        .any(|p| p.unwrap().path().extension().is_some_and(|x| x == "exe")));
                    return Err("orch_test_interrupted");
                }
            }
            Ok(reply)
        });
        if result == Err(INACTIVE) {
            break;
        }
        std::thread::sleep(Duration::from_millis(350));
    }
    assert!(!f.interrupt || cut);
}
