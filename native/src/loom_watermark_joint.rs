//! Child of Loom's real loopback TLS fixture; no product credential, desktop or external origin.
use super::*;
use crate::{
    device_authorization_lease::Grant, device_identity::Identity, device_session_client::Client,
};
use base64::Engine;
use ring::hmac::{Key, HMAC_SHA256};
use serde::Deserialize;
use std::{io::Read, path::PathBuf, sync::atomic::AtomicBool};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    origin: String,
    certificate: String,
    loom_id: String,
    identity: serde_json::Value,
    profile: PathBuf,
    phases: PathBuf,
    receiver: String,
    rounds: usize,
}

#[test]
#[ignore = "child of Loom otter_watermark_native_joint_real_https"]
fn loom_watermark_receiver_joint() {
    let mut raw = zeroize::Zeroizing::new(Vec::new());
    std::io::stdin().take(8193).read_to_end(&mut raw).unwrap();
    assert!(raw.len() <= 8192);
    let input: Input = serde_json::from_slice(&raw).expect("fixture input");
    let url = url::Url::parse(&input.origin).unwrap();
    assert_eq!(url.scheme(), "https");
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(rustls::pki_types::CertificateDer::from(
            base64::engine::general_purpose::STANDARD
                .decode(input.certificate)
                .unwrap(),
        ))
        .unwrap();
    let client = Client::new(
        &input.origin,
        roots,
        vec![std::net::SocketAddr::from((
            [127, 0, 0, 1],
            url.port().unwrap(),
        ))],
    )
    .unwrap();
    let identity =
        Identity::parse(&serde_json::to_vec(&input.identity).unwrap()).expect("synthetic identity");
    let session = client
        .issue_once(&identity, &AtomicBool::new(false), |_| {})
        .unwrap();
    let mut grant = Grant::new(session);
    let lease = grant.lease(&input.origin, now().unwrap()).unwrap();
    let control = lease.control(&client).unwrap();
    let revision_key = Key::new(HMAC_SHA256, input.receiver.as_bytes());
    let mut exchange = Exchange::default();
    for i in 0..input.rounds {
        let start = input.phases.join(format!("run-{i}"));
        let deadline = Instant::now() + Duration::from_secs(20);
        while !start.exists() {
            assert!(Instant::now() < deadline, "phase {i} timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
        exchange = exchange_watermark(
            &control,
            &input.loom_id,
            &input.receiver,
            &input.profile,
            &revision_key,
            exchange,
        )
        .expect("real watermark exchange");
        std::fs::write(input.phases.join(format!("done-{i}")), b"done").unwrap();
    }
}

#[test]
fn loom_watermark_profile_retains_invisible_and_rejects_stale_or_cancelled() {
    use crate::desktop::paired_watermark::profile::{read, write, Failure};
    let parent = crate::temp_root::local_c_temp_root();
    let _parent_pins = crate::profile_directory::pin_existing(&parent).expect("pin fixture parent");
    let root = parent.join(format!(
        "watermark-profile-{:?}",
        unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap()
    ));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("static-export-policy.json");
    let raw = br#"{"watermark":true,"template":{"enabled":false,"pattern":"base","position":4,"angle":-25,"step":[240,160],"size":21,"rgb":16777215,"opacity":70,"invisible":{"enabled":true,"pattern":"hidden","algorithm":"dct","strength":"standard","key":""}}}"#;
    std::fs::write(&path, raw).unwrap();
    let key_a = Key::new(HMAC_SHA256, b"receiver-a");
    let key_b = Key::new(HMAC_SHA256, b"receiver-b");
    let a = read(&root, &key_a).unwrap();
    let b = read(&root, &key_b).unwrap();
    assert_eq!(a.mark, b.mark);
    assert_ne!(a.revision, b.revision);
    let mut value = serde_json::to_value(&b.mark).unwrap();
    value["pattern"] = serde_json::json!("changed {width}");
    let desired: crate::desktop::paired_watermark::Mark = serde_json::from_value(value).unwrap();
    assert!(matches!(
        write(&root, &key_b, &a.revision, desired.clone(), || true),
        Err(Failure::Conflict)
    ));
    assert!(matches!(
        write(&root, &key_b, &b.revision, desired.clone(), || false),
        Err(Failure::Rejected)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), raw);
    let authorization_checks = std::cell::Cell::new(0);
    let staged_file = || {
        std::fs::read_dir(&root).unwrap().any(|item| {
            let name = item.unwrap().file_name();
            let name = name.to_str().unwrap();
            name.starts_with(".otter-watermark-") && name.ends_with(".tmp")
        })
    };
    let revoked = write(&root, &key_b, &b.revision, desired.clone(), || {
        let previous = authorization_checks.replace(authorization_checks.get() + 1);
        assert_eq!(staged_file(), previous == 1);
        previous == 0
    });
    assert!(matches!(revoked, Err(Failure::Rejected)));
    assert_eq!(authorization_checks.get(), 2);
    assert!(!staged_file());
    assert_eq!(std::fs::read(&path).unwrap(), raw);
    let next = write(&root, &key_b, &b.revision, desired.clone(), || true).unwrap();
    assert_ne!(next.revision, b.revision);
    assert_eq!(
        read(&root, &Key::new(HMAC_SHA256, b"receiver-restarted"))
            .unwrap()
            .mark,
        desired
    );
    let published = std::fs::read(&path).unwrap();
    assert!(matches!(
        write(&root, &key_b, &b.revision, b.mark, || true),
        Err(Failure::Conflict)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), published);
    assert!(!staged_file());
    let after: serde_json::Value = serde_json::from_slice(&published).unwrap();
    let before: serde_json::Value = serde_json::from_slice(raw).unwrap();
    assert_eq!(
        after["template"]["invisible"],
        before["template"]["invisible"]
    );
    std::fs::remove_file(path).unwrap();
    std::fs::remove_file(root.join(".loom-watermark.lock")).unwrap();
    std::fs::remove_dir(root).unwrap();
}
