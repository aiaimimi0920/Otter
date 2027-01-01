//! Real signature/WIC/journal and receiver decoder, without a network or user profile.
use super::*;
use crate::projection_delivery::{
    accept,
    sender::{
        self,
        tests::{frame, selection, setup},
        Preparation,
    },
};
use serde_json::{json, Value};
use std::sync::{atomic::AtomicBool, Arc};

#[test]
fn snapshot_card_survives_signed_transport_restart_and_cannot_be_updated_or_replayed() {
    let (directory, store) = setup();
    let stop = AtomicBool::new(false);
    let value = "中文 🦦\nexample";
    let selected = selection(1);
    let identity = directory.identity();
    let prepare = || {
        let mut frame = frame();
        frame.png = attach(&frame.png, value).unwrap();
        Preparation {
            selection: &selected,
            frame,
            identity_root: &identity,
            device: "device-1",
            now_ms: 1000,
        }
    };
    let intent = store
        .prepare_tracked(prepare(), true, &stop, |_| {})
        .unwrap();
    assert!(intent.envelope().snapshot_only());
    assert_eq!(
        store
            .prepare_tracked(prepare(), true, &stop, |_| {})
            .unwrap_err(),
        Error::Changed
    );
    assert_eq!(store.prepare(prepare(), &stop).unwrap_err(), Error::Changed);
    drop(intent);
    drop(store);
    let store = sender::Store::open(&directory.0, &stop).unwrap();
    let intent = store.pending(&stop).unwrap().pop().unwrap();
    assert!(intent.envelope().snapshot_only());
    let origin = intent.envelope().origin();
    let mut grant = crate::device_authorization_lease::Grant::new(
        crate::device_session_client::tests::session(origin, u64::MAX),
    );
    let request = sender::Request::new(intent.clone(), identity.clone());
    let active = request
        .activate(Arc::new(grant.lease(origin, 0).unwrap()), false)
        .unwrap();
    let body: Value = serde_json::from_slice(&active.create_body().unwrap()).unwrap();
    assert_eq!(body["targetDeviceId"], "target-1");
    let mut invitation = accept::tests::invitation(origin);
    invitation.envelope = intent.envelope().clone();
    invitation.digest = intent.digest().to_owned();
    invitation.revision = 1;
    let mut response = json!({
        "envelope":body["envelope"],"revision":1,"digest":intent.digest(),
        "linked":true,"receiverDeviceId":"target-1","receiverUnitId":invitation.receiver_unit_id(),
        "snapshot":body["snapshot"],"width":2,"height":1,
        "delivery":{"targetDeviceId":"target-1","status":"accepted"}
    });
    let parse = |v: &Value, device| {
        accept::Received::parse(&serde_json::to_vec(v).unwrap(), &invitation, origin, device)
    };
    assert!(parse(&response, "target-2").is_err());
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
    let verified = parse(&response, "target-1")
        .unwrap()
        .verify(|| false)
        .unwrap();
    unsafe { CoUninitialize() };
    assert_eq!(read(verified.png()), Some(value));
    let prior = sender::Response::parse(
        &serde_json::to_vec(&response).unwrap(),
        &intent,
        false,
        &stop,
    )
    .unwrap();
    let update = sender::update::Update::prepare(frame(), &prior, &stop)
        .unwrap()
        .unwrap();
    assert_eq!(update.body(&active).err(), Some(Error::Changed));
    response["revision"] = json!(2);
    assert!(parse(&response, "target-1").is_err());
    assert!(sender::Response::parse(
        &serde_json::to_vec(&response).unwrap(),
        &intent,
        false,
        &stop
    )
    .is_err());
}
