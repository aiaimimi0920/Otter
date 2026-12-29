//! Tests for restricted-DACL Named Pipe CLI IPC, frame bounds, and `force_redaction` exit 4 gate.
use super::*;
use crate::desktop::otter_cli_dispatch;
use otter_core::cli_protocol::{
    CaptureMode, CaptureReq, CliRequest, HistoryReq, EXIT_OK, E_PRIVACY_POLICY_BLOCKED,
};
use std::time::Duration;

fn unique_test_pipe() -> String {
    let id = unsafe { windows::Win32::System::Com::CoCreateGuid().unwrap() };
    format!(r"\\.\pipe\Otter.Cli.Test.{id:?}")
}

#[test]
fn restricted_sddl_contains_only_current_user_and_integrity_level() {
    let (user_sid, integrity_sid, session_id) = current_identity().unwrap();
    let sddl = build_restricted_sddl(&user_sid, &integrity_sid);
    assert!(sddl.contains(&user_sid));
    assert!(sddl.contains(&integrity_sid));
    for forbidden in [";WD)", ";AU)", ";AN)", ";NU)"] {
        assert!(!sddl.contains(forbidden), "SDDL too permissive: {sddl}");
    }
    let name = default_pipe_name().unwrap();
    assert!(name.starts_with(r"\\.\pipe\Otter.Cli.v1."));
    assert!(name.contains(&user_sid));
    assert!(name.ends_with(&format!(".{session_id}")));
}

#[test]
fn named_pipe_round_trip_handles_history_privacy_redline_and_oversized_frame() {
    let pipe = unique_test_pipe();
    let wake_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let wc = wake_count.clone();
    let mut server = Server::start_at(
        pipe.clone(),
        Arc::new(move || {
            wc.fetch_add(1, Ordering::AcqRel);
        }),
    )
    .unwrap();

    // 1. History request round-trip
    assert!(Server::start_at(pipe.clone(), Arc::new(|| {})).is_err());
    let pipe_c = pipe.clone();
    let client = std::thread::spawn(move || {
        crate::cli_client::send_to_pipe(
            &pipe_c,
            &CliRequest::History(HistoryReq {
                search: "err".into(),
                limit: 10,
                json: true,
            }),
        )
    });
    let pending = server
        .rx
        .lock()
        .unwrap()
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    let Action::History(query) = pending.action else {
        panic!("expected history");
    };
    let mut data = crate::capture_history::Data::default();
    data.screenshots.push(crate::capture_history::Screenshot {
        id: "s1".into(),
        thumbnail: "data:image/png;base64,AA==".into(),
        width: 100,
        height: 80,
        at: 1,
        origin: None,
        region: None,
        monitors: Vec::new(),
        original_digest: None,
        ocr_text: Some("ERR_502 gateway".into()),
        source_app: Some("Chrome".into()),
        vector_digest: None,
        preview: None,
        pending_original: None,
        pending_vectors: None,
        key: Arc::new(()),
    });
    let resp = CliResponse::ok_data(otter_cli_dispatch::filter_history_data(
        &data,
        None,
        &query.search,
        query.limit,
    ));
    assert!(pending.reply.send(Answer::Done(resp)).is_ok());
    let received = client.join().unwrap().unwrap();
    assert!(received.ok && received.exit_code == EXIT_OK);
    let result = received.data.unwrap();
    assert_eq!(result["total"], 1);
    let item = &result["items"][0];
    assert_eq!(item["id"], "s1");
    assert_eq!(item["size"], serde_json::json!([100, 80]));
    assert_eq!(item["createdAt"], "1970-01-01T00:00:00.001Z");
    assert_eq!(result["truncated"], false);
    assert_eq!(item["match"], "ERR_502 gateway");
    assert!(item["originalPath"].is_null());

    // 2. Oversized payload rejected cleanly without crashing server
    let pipe_big = pipe.clone();
    let big_resp = std::thread::spawn(move || {
        let raw_len = ((MAX_CLI_IPC_BYTES + 8) as u32).to_le_bytes();
        crate::cli_client::send_raw_to_pipe(&pipe_big, &raw_len)
    })
    .join()
    .unwrap()
    .unwrap();
    assert!(!big_resp.ok);
    assert_eq!(big_resp.exit_code, EXIT_INVALID_ARGS);
    let len = MAX_CLI_IPC_BYTES + 8;
    let mut full = (len as u32).to_le_bytes().to_vec();
    full.resize(len + 4, b'x');
    let rejected = crate::cli_client::send_raw_to_pipe(&pipe, &full).unwrap();
    assert_eq!(rejected.error_code.as_deref(), Some("E_FRAME_TOO_LARGE"));

    // 3. Verify privacy redline serialization over the pipe
    let pipe_priv = pipe.clone();
    let priv_client = std::thread::spawn(move || {
        crate::cli_client::send_to_pipe(
            &pipe_priv,
            &CliRequest::Capture(CaptureReq {
                mode: CaptureMode::Screen,
                copy: false,
                quick_access: false,
                ocr: false,
                redact: false,
                out: Some(r"C:\Users\test\shot.png".into()),
                json: true,
            }),
        )
    });
    let pending2 = server
        .rx
        .lock()
        .unwrap()
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    let Action::Capture(req) = pending2.action else {
        panic!("expected capture");
    };
    let blocked = otter_cli_dispatch::check_policy(&req, true).unwrap_err();
    assert!(pending2.reply.send(Answer::Done(blocked)).is_ok());
    let blocked = priv_client.join().unwrap().unwrap();
    assert!(!blocked.ok);
    assert_eq!(blocked.exit_code, E_PRIVACY_POLICY_BLOCKED);
    assert_eq!(
        blocked.error_code.as_deref(),
        Some("E_PRIVACY_POLICY_BLOCKED")
    );

    server.shutdown();
}

#[test]
fn pipe_ocr_reads_a_local_png_without_ui_and_shutdown_interrupts_pending_ui() {
    let pipe = unique_test_pipe();
    let mut server = Server::start_at(pipe.clone(), Arc::new(|| {})).unwrap();
    let text = " https://example.invalid/inert\0\x1b[31m ";
    let (width, height, pixels) = crate::native_barcode::tests::render_qr_pbgra(text, 6, 24);
    let png = crate::desktop::export::png_raw(
        &crate::desktop::image::Image {
            width,
            height,
            pixels: pixels.into(),
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    let path = std::env::temp_dir().join(format!("otter-cli-{:?}.png", unsafe {
        windows::Win32::System::Com::CoCreateGuid().unwrap()
    }));
    std::fs::write(&path, png.as_ref()).unwrap();
    let response = crate::cli_client::send_to_pipe(
        &pipe,
        &CliRequest::Ocr(otter_core::cli_protocol::OcrReq {
            image_path: path.to_str().unwrap().into(),
            json: true,
        }),
    );
    std::fs::remove_file(&path).unwrap();
    let result = response.unwrap();
    assert!(result.ok, "{result:?}");
    let data = result.data.unwrap();
    assert_eq!(data["codes"][0]["text"], text);
    let full = data["fullText"].as_str().unwrap();
    assert!(full.contains(r"https://example.invalid/inert\u0000\u001b[31m"));
    assert!(!full.contains(['\0', '\x1b']));
    assert!(data["textBlocks"].is_array());
    assert_eq!(data["text"], data["fullText"]);
    assert!(data["blocks"].is_array());
    assert!(data["elapsedMs"].is_u64());
    let client = std::thread::spawn(move || {
        crate::cli_client::send_to_pipe(
            &pipe,
            &CliRequest::History(HistoryReq {
                search: "busy".into(),
                limit: 1,
                json: true,
            }),
        )
    });
    let _pending = server
        .rx
        .lock()
        .unwrap()
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    server.shutdown();
    assert!(!client.join().unwrap().is_ok_and(|r| r.ok));
}
