use super::*;
use serde_json::{json, Value};
fn attachment(id: &str, device: &str, node: &str) -> Value {
    json!({"descriptor":{"attachmentId":id,"instanceId":"instance:1","deviceId":device,"hookNodeId":node},
        "lifecycle":"mounted","lifecycleRevision":7,"snapshot":{"revision":11}})
}
fn mounted() -> Value {
    json!({"instance":{"descriptor":{"instanceId":"instance:1","generation":2},"attachments":{
        "attachment:old":attachment("attachment:old","device:old","node:1"),
        "attachment:current":attachment("attachment:current","device:new","node:1")}}})
}
fn parse(value: &Value) -> Result<Binding, Error> {
    Binding::from_mount(
        &serde_json::to_vec(value).unwrap(),
        "https://loom.example",
        "device:new",
        "node:1",
    )
}
#[test]
fn selects_current_device_not_retained_old_identity_and_binds_context() {
    let binding = parse(&mounted()).unwrap();
    assert_eq!(binding.attachment(), "attachment:current");
    assert_eq!(binding.instance(), "instance:1");
    assert_eq!(binding.next_lifecycle_revision(), Ok(8));
    assert!(binding.matches("https://loom.example", "device:new", "node:1", 2));
    for (origin, device, node, generation) in [
        ("https://other.example", "device:new", "node:1", 2),
        ("https://loom.example", "device:old", "node:1", 2),
        ("https://loom.example", "device:new", "node:2", 2),
        ("https://loom.example", "device:new", "node:1", 3),
    ] {
        assert!(!binding.matches(origin, device, node, generation));
    }
}
#[test]
fn rejects_wrong_ownership_disposed_ambiguous_or_conflicting_descriptor() {
    for (field, value) in [
        ("deviceId", json!("other")),
        ("hookNodeId", json!("other")),
        ("instanceId", json!("other")),
        ("attachmentId", json!("other")),
    ] {
        let mut input = mounted();
        input["instance"]["attachments"]["attachment:current"]["descriptor"][field] = value;
        assert!(parse(&input).is_err());
    }
    let mut input = mounted();
    input["instance"]["attachments"]["attachment:current"]["lifecycle"] = json!("disposed");
    assert_eq!(parse(&input), Err(Error::Disposed));
    input = mounted();
    input["instance"]["attachments"]["attachment:second"] =
        attachment("attachment:second", "device:new", "node:1");
    assert_eq!(parse(&input), Err(Error::Ambiguous));
}
#[test]
fn response_and_revision_are_bounded_and_invalid_origins_are_rejected() {
    assert_eq!(
        Binding::from_mount(
            &vec![b' '; MAX_RESPONSE + 1],
            "https://loom.example",
            "device:new",
            "node:1"
        ),
        Err(Error::Limit)
    );
    let mut input = mounted();
    input["instance"]["attachments"]["attachment:current"]["lifecycleRevision"] = json!(u64::MAX);
    assert_eq!(
        parse(&input).unwrap().next_lifecycle_revision(),
        Err(Error::Revision)
    );
    let bytes = serde_json::to_vec(&mounted()).unwrap();
    let mount = |origin| Binding::from_mount(&bytes, origin, "device:new", "node:1");
    assert_eq!(
        mount("https://loom.example").unwrap().attachment(),
        "attachment:current"
    );
    assert_eq!(mount("http://loom.example"), Err(Error::Input));
}
