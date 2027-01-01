//! Encode the current contract directly; no legacy-capability discovery or input-selected protocol downgrade.
use super::*;
fn dummy_binding() -> wire::Binding {
    serde_json::from_value(serde_json::json!({
        "origin": "https://localhost",
        "requestId": "own",
        "deviceId": "device:1",
        "workspaceId": "workspace:1",
        "instanceId": "instance:1",
        "generation": 1,
        "artId": "vendor/art",
        "artVersion": "1.0.0",
        "packageDigest": "a".repeat(64),
        "sdkVersion": "otter.art.v1",
    }))
    .unwrap()
}
#[test]
fn current_prepare_does_not_negotiate_or_preserve_requested_old_protocols() {
    let binding = dummy_binding();
    let digest = "0".repeat(64);
    let bytes = encode_body(&PrepareBody {
        binding: &binding,
        permissions: &[],
        services: &[],
        known_source_digest: &digest,
    })
    .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["protocolVersion"], grant::package::visibility::PREPARE);
    assert_eq!(body["binding"]["requestId"], "own");
    assert_eq!(body["knownSourceDigest"], digest);
}
#[test]
fn current_prepare_keeps_the_existing_request_byte_limit() {
    let binding = dummy_binding();
    let services = vec!["s".repeat(16 * 1024)];
    assert_eq!(
        encode_body(&PrepareBody {
            binding: &binding,
            permissions: &[],
            services: &services,
            known_source_digest: "0",
        }),
        Err(Error::Limit)
    );
}
