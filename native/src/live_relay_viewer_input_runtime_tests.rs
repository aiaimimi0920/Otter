//! Regressions for release barriers, actor sequences, and no implicit control takeover in the same serial HTTP owner.
use super::*;
use crate::device_session_client::tests::{accept, fixture_with_pem, reply, request, session};
use rustls::{ServerConnection, StreamOwned};
use serde_json::json;
fn setup() -> (Arc<Queue>, Identity, RequestTarget) {
    let bytes=serde_json::to_vec(&json!({"session":{"protocolVersion":"loom.live.v1","sessionId":"live:queue",
        "sourceDeviceId":"source-1","sourceHookId":"hook-1","revision":2,"viewerDevices":["device-1"],
        "interactionCapabilities":["keyboard","cancel"]},"epoch":1,"closed":false})).unwrap();
    let id = crate::live_relay_viewer_identity::Snapshot::parse(&bytes, "live:queue")
        .unwrap()
        .identity()
        .clone();
    let media = Arc::new(
        crate::live_relay_viewer_session::ViewerSession::new(id.clone(), "device-1".into())
            .unwrap(),
    );
    let queue = Arc::new(Queue::default());
    queue.configure(
        crate::live_relay_http::input::Capabilities::parse(&bytes).unwrap(),
        &media,
    );
    let target = RequestTarget::Surface(Target {
        session: "live:queue".into(),
        surface: "surface:1".into(),
        attachment: "attachment:1".into(),
        expected: None,
        selected: Some(id.clone()),
    });
    (queue, id, target)
}
#[test]
fn cancel_reenable_serializes_release_before_second_acquire_and_stop() {
    let (listener, client, tls, _) = fixture_with_pem();
    let credential = session(client.origin(), u64::MAX);
    let peer = std::thread::spawn(move || {
        for (index, action) in ["acquire", "release", "acquire", "release"]
            .into_iter()
            .enumerate()
        {
            let mut stream = StreamOwned::new(
                ServerConnection::new(tls.clone()).unwrap(),
                accept(&listener),
            );
            let (head, body) = request(&mut stream);
            assert!(head.starts_with("POST /v1/live/sessions/live:queue/control "));
            assert_eq!(body["action"], action);
            assert_eq!(body["sequence"], index + 2);
            let response = json!({"session":{"protocolVersion":"loom.live.v1","sessionId":"live:queue","sourceDeviceId":"source-1","sourceHookId":"hook-1","revision":index+3,"viewerDevices":["device-1"],"controllerDevice":if action=="acquire"{json!("device-1")}else{serde_json::Value::Null}},"epoch":1,"closed":false});
            reply(&mut stream, 200, &serde_json::to_vec(&response).unwrap());
        }
    });
    let (queue, id, target) = setup();
    let cancel = crate::device_request_cancel::Cancel::new();
    let control = Control::new(&client, &credential, &cancel);
    let mut sender = Sender::new(
        queue.clone(),
        RequesterCursor {
            control: 1,
            input: 0,
        },
    );
    queue.request();
    assert_eq!(sender.drive(&control, &target, &id, 7), Ok(false));
    assert!(queue.status().enabled);
    queue.push(crate::live_input::Event::Key {
        code: 65,
        down: true,
    });
    queue.release();
    queue.request();
    assert_eq!(sender.drive(&control, &target, &id, 7), Ok(false));
    assert!(!queue.status().enabled);
    assert_eq!(sender.drive(&control, &target, &id, 7), Ok(false));
    assert!(queue.status().enabled);
    queue.stop();
    assert_eq!(sender.drive(&control, &target, &id, 7), Ok(true));
    assert!(!queue.cleanup_needed());
    peer.join().unwrap();
}
#[test]
fn existing_device_controller_without_local_intent_never_enables_or_owns_sender() {
    let (queue, _, _) = setup();
    let mut sender = Sender::new(
        queue.clone(),
        RequesterCursor {
            control: 17,
            input: 8,
        },
    );
    sender.observe(true);
    assert!(!sender.owned);
    assert!(!queue.cleanup_needed());
    assert!(!queue.status().enabled);
    assert_eq!(
        sender.cursor,
        RequesterCursor {
            control: 17,
            input: 8
        }
    );
}

#[test]
fn media_disconnect_release_denial_requires_exact_unowned_member_and_unchanged_actor() {
    for case in [
        "revoked", "foreign", "owner", "closed", "epoch", "control", "input", "denied", "acquire",
    ] {
        let (listener, client, tls, _) = fixture_with_pem();
        let credential = session(client.origin(), u64::MAX);
        let peer = std::thread::spawn(move || {
            let open = || {
                StreamOwned::new(
                    ServerConnection::new(tls.clone()).unwrap(),
                    accept(&listener),
                )
            };
            let mut stream = open();
            let (head, body) = request(&mut stream);
            assert!(head.starts_with("POST /v1/live/sessions/live:queue/control "));
            assert_eq!(
                body["action"],
                if case == "acquire" {
                    "acquire"
                } else {
                    "release"
                }
            );
            assert_eq!(body["sequence"], 9);
            let code = if case == "denied" {
                "live_viewer_denied"
            } else {
                "live_controller_release_denied"
            };
            reply(
                &mut stream,
                403,
                &serde_json::to_vec(&json!({"error":{"code":code}})).unwrap(),
            );
            drop(stream);
            if matches!(case, "denied" | "acquire") {
                return;
            }
            let mut stream = open();
            assert!(request(&mut stream)
                .0
                .starts_with("GET /v1/live/sessions/live:queue "));
            let mut current = json!({"session":{"protocolVersion":"loom.live.v1","sessionId":"live:queue",
                "sourceDeviceId":"source-1","sourceHookId":"hook-1","revision":5,"viewerDevices":["device-1"]},
                "epoch":1,"closed":false,"requesterControl":{"deviceId":"device-1","epoch":1,"controlSequence":8,"inputSequence":4}});
            match case {
                "foreign" => current["requesterControl"]["deviceId"] = json!("other"),
                "owner" => current["session"]["controllerDevice"] = json!("device-1"),
                "closed" => current["closed"] = json!(true),
                "epoch" => current["epoch"] = json!(2),
                "control" => current["requesterControl"]["controlSequence"] = json!(9),
                "input" => current["requesterControl"]["inputSequence"] = json!(5),
                _ => {}
            }
            reply(&mut stream, 200, &serde_json::to_vec(&current).unwrap());
        });
        let (queue, id, target) = setup();
        let cancel = crate::device_request_cancel::Cancel::new();
        let control = Control::new(&client, &credential, &cancel);
        let baseline = RequesterCursor {
            control: 8,
            input: 4,
        };
        let mut sender = Sender::new(queue.clone(), baseline);
        assert!(queue.request());
        if case != "acquire" {
            sender.owned = true;
            queue.acknowledge(true);
            queue.media_recovering(true);
        }
        let result = sender.drive(&control, &target, &id, 7);
        match case {
            "revoked" => {
                assert_eq!(result, Ok(false));
                assert!(!sender.owned && !queue.cleanup_needed());
                queue.media_recovering(false);
                assert!(!queue.status().pending);
            }
            "denied" | "acquire" => assert_eq!(result, Err(HttpError::Status(403))),
            "control" | "input" => assert_eq!(result, Err(HttpError::Cursor)),
            _ => assert!(result.is_err(), "{case}"),
        }
        assert_eq!(sender.cursor, baseline, "{case}");
        assert!(!queue.status().enabled, "{case}");
        peer.join().unwrap();
    }
}
