//! Host session-job integration test for frozen library instantiation.
use crate::{
    session_library::{
        candidate::{prepare, Prepared},
        Kind,
    },
    workspace_id::UnitId,
};
use std::sync::atomic::AtomicBool;

fn source() -> Vec<u8> {
    br#"{"stickers":[{"id":"active","x":0,"y":0,"w":10,"h":10}],"links":[],
      "otterNativeCoordinateSpace":{"version":1,"origin":[-100,20],"scale":1.5,"future":true},
      "recycleBin":[{"entryId":"entry","sourceStickerId":"old","createdAt":"legacy",
      "snapshot":{"id":"old","x":1,"y":2,"w":80,"h":60,"src":"",
        "groupId":"not-live","outputs":{"secret":"not-executed"},"executionConfig":{},
        "params":{"stale":true},"opacityNormal":0.6,"opacityMini":0.8,
        "extensionState": { "number":123456789012345678901234567890, "keep" : true },
        "ocrResult":{"text":"retained"},"filePath":"Z:/not-authorized.png"}}]}"#
        .to_vec()
}
fn run(bytes: &[u8], id: &str, mouse: (f64, f64), cancel: bool) -> Result<Prepared, String> {
    prepare(
        &crate::session_document::decode(bytes).unwrap(),
        Kind::RecycleBin,
        "entry",
        UnitId::parse(id).unwrap(),
        mouse,
        &AtomicBool::new(cancel),
    )
}

#[test]
fn prepared_snapshot_enters_existing_worker_without_granting_file_access() {
    use crate::desktop::session_job::Job;
    use std::{
        sync::{mpsc, Arc},
        time::Duration,
    };
    for file_reference in [false, true] {
        let mut value: serde_json::Value = serde_json::from_slice(&source()).unwrap();
        let snapshot = &mut value["recycleBin"][0]["snapshot"];
        snapshot.as_object_mut().unwrap().remove("filePath");
        snapshot["src"] = if file_reference {
            "Z:/never-open-this.png".into()
        } else {
            "".into()
        };
        let bytes = serde_json::to_vec(&value).unwrap();
        let prepared = run(&bytes, "worker-copy", (10.0, 20.0), false).unwrap();
        let (tx, rx) = mpsc::channel();
        let mut job = Job::start(
            prepared.bytes.as_ref().to_vec(),
            None,
            Arc::new(move || {
                tx.send(()).unwrap();
            }),
        )
        .unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        // Notification is emitted before the worker exits; poll remains non-blocking.
        job.test_wait_finished();
        let result = job.poll().unwrap();
        if file_reference {
            assert!(result
                .err()
                .unwrap()
                .contains("Session file resources require an admitted root"));
        } else {
            let ready = result.unwrap().restore.vector;
            assert_eq!(ready.candidate.placements.len(), 1);
            assert_eq!(ready.candidate.placements[0].unit, prepared.unit);
            assert_eq!(ready.candidate.placements[0].rect.x, 1.0);
            assert_eq!(ready.candidate.placements[0].rect.y, 2.0);
            assert_eq!(ready.vectors.len(), 1);
            assert!(ready.candidate.images[0].display().is_none());
        }
        assert!(job.poll().is_none());
        assert_eq!(
            crate::session_document::decode(&bytes)
                .unwrap()
                .library(Kind::RecycleBin)
                .unwrap()
                .entries()
                .len(),
            1
        );
    }
}
