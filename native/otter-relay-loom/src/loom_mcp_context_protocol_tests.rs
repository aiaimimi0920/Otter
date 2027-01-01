use super::*;
use crate::{
    device_request_cancel::Cancel, loom_local_connection::http::Local, loom_media_target::Target,
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{IpAddr, Ipv4Addr, TcpListener},
    time::Duration,
};

const NODE: &str = "loom-fixture";
const ID: &str = "fe01febcd11c";

fn body(digest: &str, expires: u64) -> serde_json::Value {
    serde_json::json!({
        "protocol": PROTOCOL, "loomId": NODE, "contextId": ID,
        "mcpHandle": format!("@otter:ctx_{ID}"), "pngSha256": digest, "expiresAtMs": expires,
    })
}

#[test]
fn loom_mcp_receipt_rejects_identity_digest_protocol_expiry_and_size() {
    let sha = digest(b"pixel data");
    let valid = body(&sha, 1000);
    let check = |v: &serde_json::Value| {
        receipt(
            &serde_json::to_vec(v).unwrap(),
            NODE,
            &sha,
            ContextLeaseTtl::Minutes15,
            100,
        )
    };
    assert_eq!(check(&valid), Some(format!("@otter:ctx_{ID}")));
    for (key, value) in [
        ("protocol", serde_json::json!("wrong")),
        ("loomId", serde_json::json!("another-hub")),
        ("pngSha256", serde_json::json!(digest(b"other pixel data"))),
        ("mcpHandle", serde_json::json!("@otter:ctx_different12")),
        ("expiresAtMs", 100.into()),
        ("expiresAtMs", 1000000.into()),
        ("unknown", "forbidden".into()),
    ] {
        let mut bad = valid.clone();
        bad[key] = value;
        assert!(check(&bad).is_none(), "{key}");
    }
    let mut oversized = serde_json::to_vec(&valid).unwrap();
    oversized.resize(MAX_RECEIPT + 1, b' ');
    assert!(receipt(&oversized, NODE, &sha, ContextLeaseTtl::Minutes15, 100).is_none());
}

#[test]
fn loom_mcp_local_post_transmits_exactly_the_confirmed_envelope() {
    let listener = TcpListener::bind((IpAddr::V4(Ipv4Addr::LOCALHOST), 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let local = Local::new(Target::new(url, Some("fixture-only".into()))).unwrap();
    let push = Push {
        png: vec![13, 37, 80].into(),
        dimensions: [1, 1],
        digest: digest(&[13, 37, 80]),
        lease: ContextLeaseTtl::BurnOnRead,
        note: Zeroizing::new("line\nnote".into()),
        ocr: None,
    };
    let wire = push.encode("550e8400-e29b-41d4-a716-446655440000").unwrap();
    let expected = wire.body.to_vec();
    let expires = now().unwrap() + 890000;
    let response = body(&push.digest, expires).to_string();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut head = String::new();
        loop {
            let mut line = String::new();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            head.push_str(&line);
        }
        let lower = head.to_ascii_lowercase();
        assert!(lower.starts_with("post /v1/otter/mcp-visual-context http/1.1\r\n"));
        assert!(lower.contains("authorization: bearer fixture-only\r\n"));
        assert!(lower.contains(&format!("content-length: {}\r\n", expected.len())));
        let mut bytes = vec![0; expected.len()];
        reader.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, expected);
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["pngBase64"], "DSVQ");
        assert_eq!(value["intentNote"], "line note");
        assert_eq!(value["burnOnFirstRead"], true);
        assert!(value.get("ocrText").is_none());
        write!(
            stream,
            "HTTP/1.1 201 Created\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        )
        .unwrap();
    });
    let received = local.visual_context(&wire.body, &Cancel::new()).unwrap();
    server.join().unwrap();
    assert!(receipt(&received, NODE, &push.digest, push.lease, now().unwrap()).is_some());
}

#[test]
fn loom_mcp_push_encode_rejects_invalid_or_bidi_ocr_text() {
    for bad in [
        "   \n\t ",
        "a\u{0007}b",
        "ok\u{202e}spoof",
        "iso\u{2066}late",
    ] {
        let push = Push {
            png: vec![13, 37, 80].into(),
            dimensions: [1, 1],
            digest: digest(&[13, 37, 80]),
            lease: ContextLeaseTtl::BurnOnRead,
            note: Zeroizing::new(String::new()),
            ocr: Some(Zeroizing::new(bad.into())),
        };
        assert!(push
            .encode("550e8400-e29b-41d4-a716-446655440000")
            .is_none());
    }
    let valid = Push {
        png: vec![13, 37, 80].into(),
        dimensions: [1, 1],
        digest: digest(&[13, 37, 80]),
        lease: ContextLeaseTtl::BurnOnRead,
        note: Zeroizing::new(String::new()),
        ocr: Some(Zeroizing::new("line 1\r\nline 2\tok".into())),
    };
    assert!(valid
        .encode("550e8400-e29b-41d4-a716-446655440000")
        .is_some());
}
