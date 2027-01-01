//! Relay/Art binding helpers extending `otter_surface_engine::surface_live_binding::Binding`.
use crate::{
    art_execution_grant::wire::Binding as GrantBinding,
    live_relay_control_runtime::Target,
    live_relay_viewer_identity::Identity,
    surface_live_binding::{Binding, Error},
};

/// Construct a local-Art view binding from a signed grant request binding.
pub fn local_art(request: &GrantBinding, node: &str, attachment: &str) -> Result<Binding, Error> {
    Binding::new_local_art(
        &request.origin,
        &request.device_id,
        &request.instance_id,
        request.generation,
        node,
        attachment,
    )
}

/// Explicit initial-view target; later discovery still rechecks catalog identity, and this cannot be used for automatic renewal.
pub fn viewer_target(
    binding: &Binding,
    selected: &Identity,
    origin: &str,
    device: &str,
    node: &str,
    generation: u64,
) -> Result<Target, Error> {
    if !binding.matches(origin, device, node, generation) {
        return Err(Error::Identity);
    }
    Ok(Target {
        session: selected.session().into(),
        surface: binding.instance().to_owned(),
        attachment: binding.attachment().to_owned(),
        expected: None,
        selected: Some(selected.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface_live_binding::Lifecycle;
    use serde_json::json;

    #[test]
    fn local_art_view_uses_explicit_host_identity_not_a_fabricated_remote_response() {
        let mut request = crate::art_local_requests::tests::request().binding;
        let local = local_art(&request, "node:1", "view:1").unwrap();
        assert_eq!(local.origin(), request.origin);
        assert_eq!(local.device(), request.device_id);
        assert_eq!(local.instance(), request.instance_id);
        assert_eq!(local.node(), "node:1");
        assert_eq!(local.attachment(), "view:1");
        assert_eq!(local.lifecycle(), Lifecycle::Active);
        assert!(local_art(&request, "", "view:1").is_err());
        request.generation = 0;
        assert!(local_art(&request, "node:1", "view:1").is_err());
    }

    #[test]
    fn binding_viewer_target_checks_context() {
        let mounted = json!({"instance":{"descriptor":{"instanceId":"instance:1","generation":2},"attachments":{
            "attachment:current":{"descriptor":{"attachmentId":"attachment:current","instanceId":"instance:1","deviceId":"device:new","hookNodeId":"node:1"},
            "lifecycle":"mounted","lifecycleRevision":7,"snapshot":{"revision":11}}}}});
        let binding = Binding::from_mount(
            &serde_json::to_vec(&mounted).unwrap(),
            "https://loom.example",
            "device:new",
            "node:1",
        )
        .unwrap();
        let snapshot = crate::live_relay_viewer_identity::Snapshot::parse(
            br#"{"session":{"protocolVersion":"loom.live.v1","sessionId":"live:1","sourceDeviceId":"source:1","sourceHookId":"hook:1","revision":1,"viewerDevices":[]},"epoch":1,"closed":false}"#,
            "live:1",
        )
        .unwrap();
        let target = viewer_target(
            &binding,
            snapshot.identity(),
            "https://loom.example",
            "device:new",
            "node:1",
            2,
        )
        .unwrap();
        assert_eq!(target.surface, "instance:1");
        assert_eq!(target.attachment, "attachment:current");
        assert_eq!(target.selected.as_ref(), Some(snapshot.identity()));
        assert!(target.expected.is_none());
        assert!(viewer_target(
            &binding,
            snapshot.identity(),
            "https://loom.example",
            "device:old",
            "node:1",
            2,
        )
        .is_err());
    }
}
