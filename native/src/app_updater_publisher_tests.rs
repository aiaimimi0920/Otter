use super::*;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::json;
use sha2::{Digest, Sha256};

const RESOURCE: &str = "01234567-0123-4123-8123-012345678901";

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn report(case: &str) -> String {
    let key = Ed25519KeyPair::from_seed_unchecked(&[31; 32]).unwrap();
    let app = br#"{"schemaVersion":1,"entry":"otter.exe","platform":"windows-x86_64","version":"1.10.0+windows.x64.stable"}"#;
    let files = [
        ("otter.exe", &b"MZ-EXE"[..]),
        ("otter_live_hover_hook.dll", &b"MZ-DLL"[..]),
        ("application.json", &app[..]),
    ];
    let payload = files.map(|(name, data)| (name, data.len(), digest(data)));
    let product = if case == "other product" {
        "loom"
    } else {
        "otter"
    };
    let message = serde_json::to_vec(&(SCHEMA, product, RESOURCE, payload)).unwrap();
    let mut publisher = json!({"schema":SCHEMA, "product":product, "resourceId":RESOURCE,
        "publicKey":STANDARD.encode(key.public_key().as_ref()),"signature":STANDARD.encode(key.sign(&message).as_ref())});
    if case == "unknown field" {
        publisher["extra"] = json!(1);
    }
    if case == "invalid signature" {
        publisher["signature"] = json!(STANDARD.encode([0; 64]));
    }
    let mut signed = publisher.to_string();
    if case == "duplicate key" {
        signed.insert_str(1, "\"product\":\"otter\",");
    }
    let mut rows = Vec::new();
    let mut lines = String::new();
    for (name, data) in files
        .into_iter()
        .chain([("publisher.json", signed.as_bytes())])
    {
        let data = if case == "changed DLL" && name.ends_with(".dll") {
            &b"MZ-NEW"[..]
        } else {
            data
        };
        let body = if name.ends_with(".json") {
            STANDARD.encode(data)
        } else {
            String::new()
        };
        lines.push_str(&format!(
            "{}:{}:{}:{body}\r\n",
            STANDARD.encode(name),
            data.len(),
            digest(data)
        ));
        rows.push(json!({"path":name,"size":data.len(),"sha256":digest(data)}));
    }
    if case == "duplicate row" {
        rows[1] = rows[0].clone();
    }
    if case == "unlisted signature" {
        rows.pop();
    }
    let manifest =
        json!({"schema":"neuro-software-package-v1","kind":"application","files":rows}).to_string();
    let exe = if case == "changed extraction" {
        digest(b"other")
    } else {
        digest(b"MZ-EXE")
    };
    let dll = if case == "changed DLL" {
        digest(b"MZ-NEW")
    } else {
        digest(b"MZ-DLL")
    };
    format!(
        "{lines}{}:{}:{}:{}\r\n{exe}{dll}",
        STANDARD.encode("manifest.json"),
        manifest.len(),
        digest(manifest.as_bytes()),
        STANDARD.encode(manifest)
    )
}

#[test]
fn publisher_binds_all_files_and_extracted_payloads_before_handoff() {
    let pair = Ed25519KeyPair::from_seed_unchecked(&[31; 32]).unwrap();
    let key = pair.public_key().as_ref().try_into().unwrap();
    let policy = || {
        Some(Policy {
            resource: RESOURCE,
            version: "1.10.0",
            key: Some(&key),
        })
    };
    assert_eq!(
        verify(&report("valid"), policy()).unwrap(),
        (digest(b"MZ-EXE"), digest(b"MZ-DLL"))
    );
    for case in [
        "other product",
        "unknown field",
        "invalid signature",
        "duplicate key",
        "changed DLL",
    ] {
        assert_eq!(
            verify(&report(case), policy()).unwrap_err(),
            UNTRUSTED,
            "{case}"
        );
    }
    for case in ["duplicate row", "unlisted signature", "changed extraction"] {
        assert_eq!(verify(&report(case), policy()).unwrap_err(), BAD, "{case}");
    }
}
