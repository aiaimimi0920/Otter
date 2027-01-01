//! Private framing, protocol and Windows process ownership. These fixtures do
//! not talk to a Hub, inspect real user profiles or authorize remote work.
use super::*;
use serde_json::json;
use std::io::Write;

#[test]
fn one_probe_line_and_an_exact_device_node_id_are_required() {
    let status = "orch.otter-node.v1 windows-x86_64";
    for suffix in ["\n", "\r\n"] {
        validate_probe(format!("{status}{suffix}").as_bytes()).unwrap();
    }
    for line in [
        format!("{status}\n\n"),
        format!("{status}\nother\n"),
        format!(" {status}\n"),
        format!("{status} \n"),
        status.into(),
        "orch.loom-node.v1 windows-x86_64\n".into(),
        "orch.otter-node.v1 windows-aarch64\n".into(),
    ] {
        assert_eq!(validate_probe(line.as_bytes()), Err(PROBE), "{line:?}");
    }
    let id = format!("orch-loom-{}", "fa53".repeat(16));
    assert!(valid_node(&id));
    for bad in [
        &id[..id.len() - 1],
        &id.to_uppercase(),
        &format!("{id}a"),
        "--hub",
    ] {
        assert!(!valid_node(bad));
    }
}

#[test]
fn ndjson_limits_apply_to_payload_bytes_without_consuming_the_next_frame() {
    let value = json!({"type":"welcome", "message":"hello\nU\r\n"});
    let mut bytes = pipe::encode(&value).unwrap();
    assert_eq!(bytes.iter().filter(|&&b| b == b'\n').count(), 1);
    bytes.extend_from_slice(b"{}\r\n");
    let mut stream = &bytes[..];
    let decoded: Value =
        crate::json_utf8::from_slice(&pipe::read_frame(&mut stream).unwrap()).unwrap();
    assert_eq!(decoded, value);
    assert_eq!(pipe::read_frame(&mut stream).unwrap(), b"{}");
    assert_eq!(pipe::read_frame(&mut stream), Err(EXIT));
    for mut input in [&b"{}"[..], b"\n", b"{\r}\n", b"{}\r\r\n"] {
        assert_eq!(pipe::read_frame(&mut input), Err(WIRE));
    }
    for invalid in [
        json!("U"),
        json!({"event":"node_drain"}),
        json!({"type":"welcome", "event":null}),
    ] {
        assert_eq!(pipe::encode(&invalid), Err(WIRE));
    }
    const MAX: usize = 1024 * 1024;
    let fixed = pipe::encode(&json!({"type":"log", "s":""})).unwrap().len() - 1;
    let mut frame = json!({"type":"log", "s":"a".repeat(MAX - fixed)});
    let encoded = pipe::encode(&frame).unwrap();
    assert_eq!(encoded.len(), MAX + 1);
    assert_eq!(pipe::read_frame(&mut &encoded[..]).unwrap().len(), MAX);
    frame["s"] = json!("a".repeat(MAX - fixed + 1));
    assert_eq!(pipe::encode(&frame), Err(WIRE));
    let mut overflow = vec![b'x'; MAX + 1];
    overflow.push(b'\n');
    assert_eq!(pipe::read_frame(&mut &overflow[..]), Err(WIRE));
}

#[test]
fn a_job_owned_child_receives_a_drain_line_and_exits_on_stdin_eof() {
    const FIXTURE: &str = "OTTER_TEST_ORCH_PIPE_CHILD";
    if std::env::var(FIXTURE).as_deref() == Ok("fixture-only") {
        let mut text = String::new();
        std::io::stdin()
            .take(128)
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "{\"type\":\"welcome\"}\nU\n");
        println!("OTTER_MANAGED_EOF_OK");
        return;
    }
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--nocapture", "--exact", "loom_compute::process::tests::a_job_owned_child_receives_a_drain_line_and_exits_on_stdin_eof"])
        .env(FIXTURE, "fixture-only")
        .env_remove("OTTER_NATIVE_PROFILE_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut owner = Managed::spawn(&mut command, &|| Ok(())).unwrap();
    let mut input = owner.child.stdin.take().unwrap();
    input
        .write_all(&pipe::encode(&json!({"type":"welcome"})).unwrap())
        .unwrap();
    input.write_all(b"U\n").unwrap();
    drop(input);
    assert!(owner.wait_success(Duration::from_secs(10)));
    let mut receipt = String::new();
    owner
        .child
        .stdout
        .take()
        .unwrap()
        .take(4096)
        .read_to_string(&mut receipt)
        .unwrap();
    assert!(receipt.contains("OTTER_MANAGED_EOF_OK"));
}

#[test]
fn revocation_while_suspended_prevents_resuming_a_child() {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .arg("--help")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let called = std::cell::Cell::new(false);
    let result = Managed::spawn(&mut command, &|| {
        if called.replace(true) {
            Err(crate::loom_compute::INACTIVE)
        } else {
            Ok(())
        }
    });
    assert_eq!(result.err(), Some(crate::loom_compute::INACTIVE));
}
