//! Loopback TLS against an actual signed child. The first grant really expires;
//! the next click must use its replacement without resetting the JS context.
use super::*;
use crate::surface_javascript::{
    fixture as js,
    signed::runtime::{Operation, Runtime},
};
use std::sync::mpsc;

const ACTION: &str = "art-action:quote";
const PANEL: &str = r#"
NeuroSurface.define({async mount({root}) {
 const value = document.createElement('span');
 const initial = await NeuroSurface.service('art-action:quote',{},5000);
 let count = initial.price;
 value.textContent = String(initial.price);
 const button = document.createElement('button');
 button.textContent = 'Quote';
 button.addEventListener('click', async () => {
    const result = await NeuroSurface.service('art-action:quote',{},5000);
    value.textContent = String(++count) + ':' + result.price;
 });
 root.appendChild(value);
 root.appendChild(button);
}});
"#;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scenario {
    Renew,
    Denied,
    ChangedSource,
    BadProof,
    Disconnect,
    Revoked,
}

fn grant_reply(origin: &str, phase: u64, expiry: u64, case: Scenario) -> (Value, wire::Grant) {
    let mut data = response_with_service(origin, PANEL, ACTION);
    let mut grant: wire::Grant = serde_json::from_slice(
        &STANDARD
            .decode(data["grant"]["payload"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    grant.grant_id = format!("grant:phase-{phase}");
    grant.expires_at_ms = expiry;
    grant.offline_until_ms = 0;
    if phase == 2 && case == Scenario::ChangedSource {
        grant.source.digest = "b".repeat(64);
        grant.source.resource_id = format!("sha256:{}", grant.source.digest);
    }
    let bytes = serde_json::to_vec(&grant).unwrap();
    data["grant"]["payload"] = STANDARD.encode(&bytes).into();
    data["grant"]["signature"] = STANDARD
        .encode(key().sign(&[wire::DOMAIN, &bytes].concat()).as_ref())
        .into();
    super::super::cache_tests::package_response(&mut data, "");
    if phase == 2 {
        data["source"] = Value::Null;
        if case == Scenario::BadProof {
            data["package"]["signature"] = "invalid".into();
        }
    }
    (data, grant)
}

fn run(case: Scenario) {
    let (listener, client, config) = fixture();
    let origin = client.origin().to_owned();
    let mut device = DeviceGrant::new(session(&origin, now_ms() + 180_000));
    let lease = Arc::new(device.lease(&origin, now_ms()).unwrap());
    let temp = crate::art_cache_fixture::Directory::new();
    let store = crate::device_identity_store::Store::new(&temp).unwrap();
    let mut identity = store.load_or_create().unwrap();
    store.bind_and_save(&mut identity, "device-1").unwrap();
    drop(identity);
    let cache = crate::art_source_cache::Store::new(&temp);
    let peer_lease = lease.clone();
    let (published, renewed) = mpsc::channel();
    let peer = std::thread::spawn(move || {
        let next_stream = || {
            StreamOwned::new(
                ServerConnection::new(config.clone()).unwrap(),
                accept(&listener),
            )
        };
        let mut first = next_stream();
        let (head, body) = request(&mut first);
        assert!(head.starts_with("POST /v3/art/local/prepare-package "));
        let until = now_ms() + 4500;
        let (data, original) = grant_reply(&origin, 1, until, case);
        reply(&mut first, 200, &serde_json::to_vec(&data).unwrap());
        drop(first);
        answer_quote(&next_stream, &data["grant"], &original.grant_id, 41);

        let mut second = next_stream();
        let (renew_head, renew_body) = request(&mut second);
        assert!(renew_head.starts_with("POST /v3/art/local/prepare-package "));
        assert!(renew_head
            .to_ascii_lowercase()
            .contains("authorization: device fixture-secret\r\n"));
        assert_ne!(
            head.lines().find(|line| line
                .to_ascii_lowercase()
                .starts_with("x-loom-device-nonce:")),
            renew_head.lines().find(|line| line
                .to_ascii_lowercase()
                .starts_with("x-loom-device-nonce:"))
        );
        assert_eq!(renew_body["binding"], body["binding"]);
        assert_eq!(renew_body["permissions"], body["permissions"]);
        assert_eq!(renew_body["services"], body["services"]);
        assert_eq!(renew_body["knownSourceDigest"], original.source.digest);
        assert!(now_ms() < until);
        match case {
            Scenario::Denied => reply(&mut second, 403, b"{}"),
            Scenario::Revoked => peer_lease.revoke(),
            Scenario::Disconnect => {}
            _ => {
                let (data, successor) = grant_reply(&origin, 2, now_ms() + 120_000, case);
                reply(&mut second, 200, &serde_json::to_vec(&data).unwrap());
                if case == Scenario::Renew {
                    published.send(until).unwrap();
                    drop(second);
                    answer_quote(&next_stream, &data["grant"], &successor.grant_id, 42);
                    assert!(now_ms() >= until);
                }
            }
        }
    });
    let mut input = input(client.origin());
    input.permissions.push(wire::Permission::LoomService);
    input.services.push(ACTION.into());
    let prepared = Prepared::fetch_resumable(&client, lease, input, pin(), &cache).unwrap();
    let old_viewer = prepared.viewer_proof().unwrap();
    let mut runtime =
        Runtime::start(prepared, view(client.origin()), js::snapshot(1, 0), true).unwrap();
    let binding = runtime.binding().clone();
    if case == Scenario::Renew {
        let first = take_frame(&mut runtime);
        assert_eq!(js::text(&first.scene), "41");
        let until = renewed.recv_timeout(Duration::from_secs(5)).unwrap();
        std::thread::sleep(Duration::from_millis(until.saturating_sub(now_ms()) + 15));
        assert!(
            old_viewer.validate().is_err(),
            "viewer proof must not inherit the new execution expiry"
        );
        let target = first.scene.root().children()[1].id().to_owned();
        runtime.submit(&binding, Operation::Click(target)).unwrap();
        assert_eq!(js::text(&take_frame(&mut runtime).scene), "42:42");
        runtime.request_stop();
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(result) = runtime.take_exit() {
            assert!(result.is_err(), "{case:?}");
            break;
        }
        assert!(Instant::now() < deadline, "{case:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(runtime.validate(&binding).is_err());
    peer.join().unwrap();
}

fn answer_quote(
    next_stream: &impl Fn() -> StreamOwned<
        ServerConnection,
        otter_media::loom_bridge_stream::BridgeStream,
    >,
    grant: &Value,
    grant_id: &str,
    price: u64,
) {
    let mut call = next_stream();
    let (head, body) = request(&mut call);
    assert!(head.starts_with("POST /v1/art/local/service/submit "));
    assert_eq!(body["owner"]["grantId"], grant_id);
    assert_eq!(&body["grant"], grant);
    let terminal = json!({"protocolVersion":"loom.art.local.service.v1","owner":body["owner"],
        "sequence":1,"status":"succeeded","output":{"price":price},"progress":null,"error":null});
    reply(&mut call, 200, &serde_json::to_vec(&terminal).unwrap());
    drop(call);
    let mut ack = next_stream();
    let (head, acknowledged) = request(&mut ack);
    assert!(head.starts_with("POST /v1/art/local/service/acknowledge "));
    assert_eq!(acknowledged["control"]["owner"], body["owner"]);
    assert_eq!(&acknowledged["control"]["grant"], grant);
    reply(&mut ack, 200, b"{\"acknowledged\":true}");
}

fn take_frame(runtime: &mut Runtime) -> crate::surface_javascript::Frame {
    let binding = runtime.binding().clone();
    let deadline = Instant::now() + Duration::from_secs(7);
    loop {
        if let Some(result) = runtime.take_reply(&binding) {
            return result.unwrap();
        }
        assert!(!runtime.finished() && Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn local_art_service_runtime_renews_without_remounting_or_reusing_the_old_grant() {
    let _serial = js::SERIAL.lock().unwrap();
    run(Scenario::Renew);
}

#[test]
fn local_art_service_runtime_renewal_stops_on_denial_disconnect_revocation_or_changed_proof() {
    let _serial = js::SERIAL.lock().unwrap();
    for case in [
        Scenario::Denied,
        Scenario::ChangedSource,
        Scenario::BadProof,
        Scenario::Disconnect,
        Scenario::Revoked,
    ] {
        run(case);
    }
}
