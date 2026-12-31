use super::*;
use std::fs;

const ID: &str = "otter.01234567-0123-4123-8123-012345678901";

fn release() -> Value {
    json!({"schemaVersion":1,"product":"otter","kind":"application","status":"ready","items":[{
        "id":"otter","resourceId":&ID[6..],"publicationId":"01234567-0123-4123-8123-012345678902",
        "version":"1.10.0","target":"windows-x64","size":4,"sha256":"a".repeat(64),"source":"github",
        "license":"MIT","url":format!("{RELEASES}/download/v1.10.0/otter.zip")
    }]})
}

fn external(feed: &Value) -> Result<CheckOutcome, String> {
    resolve(
        ID,
        None,
        "external",
        Some("cdn.example.org"),
        "1.9.0",
        |url, post| {
            assert_eq!(
                url,
                format!("{ORIGIN}/v1/catalog/external-releases/otter/application")
            );
            assert!(post.is_none());
            Ok(feed.to_string().into_bytes())
        },
    )
}

#[test]
fn rejects_foreign_ambiguous_changed_or_withdrawn_updates_before_download() {
    let mut feed = release();
    let CheckOutcome::Available(info) = external(&feed).unwrap() else {
        panic!()
    };
    let alive = AtomicBool::new(true);
    for (key, value) in [
        (
            "url",
            json!("https://github.com/other/Otter/releases/download/v1.10.0/otter.zip"),
        ),
        ("version", json!("1.0.1")),
        ("resourceId", json!("01234567-0123-4123-8123-012345678903")),
        ("size", json!(96_000_001)),
        ("sha256", json!("A".repeat(64))),
    ] {
        let mut bad = feed.clone();
        bad["items"][0][key] = value;
        assert!(external(&bad).is_err(), "{key}");
    }
    let mut both = feed.clone();
    both["items"]
        .as_array_mut()
        .unwrap()
        .push(feed["items"][0].clone());
    assert!(external(&both).is_err());
    feed["items"][0]["source"] = json!("https");
    feed["items"][0]["url"] = json!("https://cdn.example.org/otter.zip");
    assert!(matches!(external(&feed), Ok(CheckOutcome::Available(_))));
    assert!(stage(&info, &alive, || external(&feed), |_, _| panic!()).is_err());
    feed["items"][0]["url"] = json!("https://cdn.example.org.evil.test/otter.zip");
    assert!(external(&feed).is_err());
    feed["items"] = json!([]);
    assert!(stage(&info, &alive, || external(&feed), |_, _| panic!()).is_err());
    assert!(stage(
        &info,
        &alive,
        || external(&release()),
        |_, _| Ok(vec![0; 4])
    )
    .is_err());
    assert!(resolve("otter.bad", None, "r2", None, "1.9.0", |_, _| panic!()).is_err());
    for invalid in [
        "",
        "not-a-key",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
    ] {
        assert!(resolve(
            ID,
            Some(invalid),
            "external",
            None,
            "1.9.0",
            |_, _| panic!()
        )
        .is_err());
    }
    // The same publication under a different local trust policy must prompt a fresh check.
    assert!(stage(
        &info,
        &alive,
        || resolve(
            ID,
            Some("AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE="),
            "external",
            None,
            "1.9.0",
            |_, _| Ok(release().to_string().into_bytes())
        ),
        |_, _| panic!()
    )
    .is_err());
}

#[test]
fn r2_binds_the_published_path_target_and_host_plan() {
    let mut candidate = json!({"version":"1.10.0","versionId":"01234567-0123-4123-8123-012345678903",
        "publicationId":"01234567-0123-4123-8123-012345678902","size":45,"sha256":"0".repeat(64),"policy":"application-zip-format-v1",
        "target":{"platform":"windows","arch":"x64","channel":"stable"},"download":{"mode":"public","contentPath":"/v1/catalog/01234567-0123-4123-8123-012345678902/package"}});
    let read = |c: &Value| {
        resolve(ID, None, "r2", None, "1.9.0", |url, post| {
            assert_eq!(url, format!("{ORIGIN}/v1/catalog/apps/{ID}/updates"));
            assert_eq!(
                serde_json::from_str::<Value>(post.unwrap()).unwrap()["hostVersion"],
                "1.9.0"
            );
            Ok(json!({"appId":ID,"revision":1,"incomplete":false,"items":[{"role":"host","kind":"application","status":"update_available","resourceId":&ID[6..],"candidate":c}],"plan":{"status":"recheck_host","order":[&ID[6..]]}}).to_string().into_bytes())
        })
    };
    assert!(matches!(read(&candidate), Ok(CheckOutcome::Available(_))));
    candidate["target"]["arch"] = json!("arm64");
    assert!(read(&candidate).is_err());
    candidate["target"]["arch"] = json!("x64");
    candidate["download"]["contentPath"] = json!("/v1/catalog/other/package");
    assert!(read(&candidate).is_err());
}

#[test]
#[ignore = "Requires the isolated AssetLibrary Worker fixture"]
fn otter_standalone_worker_trial() {
    let root = std::env::temp_dir();
    let app = fs::read_to_string(root.join("app-id.txt")).unwrap();
    let pin = setting("LOOM_ASSET_LIBRARY_OTTER_PUBLISHER_KEY")
        .unwrap()
        .unwrap();
    let key = publisher::decode_key(&pin).unwrap();
    let resource = app.split_once('.').unwrap().1;
    let alive = AtomicBool::new(true);
    for source in ["r2", "external"] {
        let read = || {
            resolve(&app, Some(&pin), source, None, "1.9.0", |_, post| {
                assert_eq!(post.is_some(), source == "r2");
                Ok(fs::read(root.join(format!("{source}.json"))).unwrap())
            })
        };
        let CheckOutcome::Available(info) = read().unwrap() else {
            panic!()
        };
        let bytes = fs::read(root.join(format!("{source}.zip"))).unwrap();
        let staged = stage(&info, &alive, read, |url, size| {
            assert!(url.starts_with(if source == "r2" { ORIGIN } else { RELEASES }));
            assert_eq!(size, bytes.len());
            Ok(bytes.clone())
        })
        .unwrap();
        drop(staged);
        let digest = &info.catalog.as_ref().unwrap().digest;
        assert!(Staged::prepare_catalog(
            &bytes,
            digest,
            &alive,
            publisher::Policy {
                resource,
                version: "1.11.0",
                key: Some(&key),
            }
        )
        .is_err_and(|e| e == "Invalid Otter package"));
    }
    let wrong = [17; 32];
    for (name, pin) in [
        ("unsigned", Some(&key)),
        ("external", None),
        ("external", Some(&wrong)),
        ("tampered", Some(&key)),
        ("other-resource", Some(&key)),
        ("reordered", Some(&key)),
    ] {
        let bytes = fs::read(root.join(format!("{name}.zip"))).unwrap();
        let mut feed: Value =
            serde_json::from_slice(&fs::read(root.join("external.json")).unwrap()).unwrap();
        use base64::{engine::general_purpose::STANDARD, Engine};
        use sha2::{Digest, Sha256};
        feed["items"][0]["size"] = json!(bytes.len());
        feed["items"][0]["sha256"] = json!(format!("{:x}", Sha256::digest(&bytes)));
        let read = || {
            resolve(
                &app,
                pin.map(|k| STANDARD.encode(k)).as_deref(),
                "external",
                None,
                "1.9.0",
                |_, _| Ok(feed.to_string().into_bytes()),
            )
        };
        let CheckOutcome::Available(info) = read().unwrap() else {
            panic!()
        };
        let result = stage(&info, &alive, read, |_, _| Ok(bytes.clone()));
        assert_eq!(
            result.err().as_deref(),
            Some("Otter publisher verification failed"),
            "{name}"
        );
        if name == "unsigned" {
            let digest = &info.catalog.as_ref().unwrap().digest;
            drop(
                Staged::prepare_catalog(
                    &bytes,
                    digest,
                    &alive,
                    publisher::Policy {
                        resource,
                        version: "1.10.0",
                        key: None,
                    },
                )
                .unwrap(),
            );
        }
    }
    assert!(!fs::read_dir(root).unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".otter-update-")));
}
