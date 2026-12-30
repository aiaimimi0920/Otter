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
    assert!(resolve("otter.bad", "r2", None, "1.9.0", |_, _| panic!()).is_err());
}

#[test]
fn r2_binds_the_published_path_target_and_host_plan() {
    let mut candidate = json!({"version":"1.10.0","versionId":"01234567-0123-4123-8123-012345678903",
        "publicationId":"01234567-0123-4123-8123-012345678902","size":45,"sha256":"0".repeat(64),"policy":"application-zip-format-v1",
        "target":{"platform":"windows","arch":"x64","channel":"stable"},"download":{"mode":"public","contentPath":"/v1/catalog/01234567-0123-4123-8123-012345678902/package"}});
    let read = |c: &Value| {
        resolve(ID, "r2", None, "1.9.0", |url, post| {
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
    let alive = AtomicBool::new(true);
    for source in ["r2", "external"] {
        let read = || {
            resolve(&app, source, None, "1.9.0", |_, post| {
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
        assert!(Staged::prepare_catalog(&bytes, digest, &alive, "1.11.0").is_err());
    }
}
