//! Unit tests for W3-6 CLI wire protocol, path validation, bounds, and privacy error serialization.
use super::*;

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|v| (*v).to_owned()).collect()
}

#[test]
fn parses_all_four_public_subcommands_and_ignores_internal_flags() {
    assert!(parse_cli_args(&s(&["--capture"])).is_none());
    assert!(parse_cli_args(&s(&["--smoke-test"])).is_none());
    assert!(parse_cli_args(&s(&[])).is_none());

    let cap = parse_cli_args(&s(&[
        "capture",
        "--mode",
        "screen",
        "--copy",
        "--quick-access",
        "--ocr",
        "--redact",
        "--out",
        r"C:\Users\test\shot.png",
        "--json",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(
        cap,
        CliRequest::Capture(CaptureReq {
            mode: CaptureMode::Screen,
            copy: true,
            quick_access: true,
            ocr: true,
            redact: true,
            out: Some(r"C:\Users\test\shot.png".into()),
            json: true,
        })
    );

    let pin = parse_cli_args(&s(&[
        "pin",
        r"D:\shots\a.png",
        "--group",
        "Docs",
        "--x",
        "-100",
        "--y",
        "42",
        "--json",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(
        pin,
        CliRequest::Pin(PinReq {
            image_path: r"D:\shots\a.png".into(),
            group: Some("Docs".into()),
            x: Some(-100),
            y: Some(42),
            json: true,
        })
    );

    let ocr = parse_cli_args(&s(&["ocr", r"C:\temp\qr.png", "--json"]))
        .unwrap()
        .unwrap();
    assert_eq!(
        ocr,
        CliRequest::Ocr(OcrReq {
            image_path: r"C:\temp\qr.png".into(),
            json: true,
        })
    );

    let hist = parse_cli_args(&s(&["history", "--search", "error 502", "--json"]))
        .unwrap()
        .unwrap();
    assert_eq!(
        hist,
        CliRequest::History(HistoryReq {
            search: "error 502".into(),
            limit: 20,
            json: true,
        })
    );
}

#[test]
fn rejects_traversal_relative_unc_device_and_system_paths() {
    for bad in [
        "",
        "relative.png",
        r"sub\file.png",
        r"C:\Users\a\..\secret.png",
        r"\\server\share\a.png",
        r"\\?\C:\temp\a.png",
        r"\\.\pipe\foo",
        r"C:\temp\CON.png",
        r"C:\temp\nul",
        r"C:\Windows\System32\x.png",
        r"C:\Program Files\Otter\x.png",
        r"C:\ProgramData\Microsoft\x.png",
        r"C:\temp\a.png:stream",
        r"C:\temp\CONIN$.png",
        r"C:\temp\com¹",
        r"C:\temp\bad.",
        r"C:\temp\a*b.png",
        r"C:\temp\",
        r"C:\PROGRA~1\x.png",
        r"C:\Windows \file",
    ] {
        assert!(
            validate_local_abs_path(bad).is_err(),
            "expected rejection for {bad:?}"
        );
    }
    assert!(validate_local_abs_path(r"C:\Users\dev\out.png").is_ok());
    assert!(validate_local_abs_path("D:/notes/assets/pic.webp").is_ok());
}

#[test]
fn enforces_16kib_bound_deny_unknown_and_privacy_exit_code() {
    let oversized = vec![b' '; MAX_CLI_IPC_BYTES + 1];
    assert!(decode_request(&oversized).is_err());
    assert!(decode_response(&oversized).is_err());
    let exact = "x".repeat(MAX_CLI_IPC_BYTES - 2);
    assert_eq!(encode_frame(&exact).unwrap().len(), MAX_CLI_IPC_BYTES + 4);
    assert!(encode_frame(&(exact + "x")).is_err());
    assert!(decode_request(br#"{"cmd":"capture","mode":"last","mode":"screen"}"#).is_err());
    assert!(decode_response(br#"{"ok":false,"ok":true,"exitCode":0}"#).is_err());

    let big_req = CliRequest::History(HistoryReq {
        search: "x".repeat(512),
        limit: 20,
        json: true,
    });
    let frame = encode_frame(&big_req).unwrap();
    let len = u32::from_le_bytes(frame[..4].try_into().unwrap()) as usize;
    assert!(len <= MAX_CLI_IPC_BYTES);
    assert_eq!(decode_request(&frame[4..]).unwrap(), big_req);

    assert!(decode_request(br#"{"cmd":"ocr","imagePath":"C:\\a.png","extra":1}"#).is_err());
    assert!(decode_response(br#"{"ok":true,"exitCode":0,"extra":true}"#).is_err());
    for bad in [
        r#"{"cmd":"history"}"#,
        r#"{"cmd":"history","search":false}"#,
        r#"{"cmd":"pin","imagePath":"C:/a.png","x":1}"#,
    ] {
        assert!(decode_request(bad.as_bytes()).is_err(), "{bad}");
    }
    assert!(decode_response(br#"{"ok":true,"exitCode":4}"#).is_err());
    for args in [
        vec!["history", "--search", "--release"],
        vec!["pin", "C:/foo.png", "--group", "--work"],
        vec!["history", "--search=--json", "--json"],
    ] {
        assert!(parse_cli_args(&s(&args)).unwrap().is_ok(), "{args:?}");
    }
    for args in [
        vec!["history", "--search=a", "--search", "b"],
        vec!["capture", "--mode", "last", "--mode", "screen"],
        vec!["history", "--search", "--json"],
        vec!["history", "--search", "   "],
        vec!["pin", "C:/foo.png", "--x", "3"],
    ] {
        assert!(parse_cli_args(&s(&args)).unwrap().is_err(), "{args:?}");
    }

    let blocked = CliResponse::privacy_blocked("force_redaction requires --redact");
    assert_eq!(blocked.exit_code, E_PRIVACY_POLICY_BLOCKED);
    assert_eq!(blocked.exit_code, 4);
    let encoded = encode_frame(&blocked).unwrap();
    let decoded = decode_response(&encoded[4..]).unwrap();
    assert_eq!(decoded, blocked);
    assert_eq!(
        decoded.error_code.as_deref(),
        Some("E_PRIVACY_POLICY_BLOCKED")
    );
}
