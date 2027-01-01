//! Desktop-coupled relay, surface, live-visibility, and tile test suites kept in the Windows host crate.
#[cfg(any(
    not(feature = "scoped-tests"),
    feature = "test-loom",
    feature = "test-surface",
    feature = "test-live"
))]
mod art_prepare_host {
    #[allow(unused_imports)]
    use crate::{
        device_request_cancel::Cancel,
        device_session_client::Client,
        live_relay_http::{Control, Error as LiveError},
    };
    #[allow(unused_imports)]
    use otter_relay_loom::device_session_client::tests::{
        accept, fixture, fixture_with_host, fixture_with_pem, reply, request, request_result,
        session,
    };
    #[allow(unused_imports)]
    use rustls::{RootCertStore, ServerConfig, ServerConnection, StreamOwned};
    #[allow(unused_imports)]
    use std::{
        io::{self, Read, Write},
        net::TcpListener,
        sync::Arc,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    #[path = "../../art_prepare_http_tests.rs"]
    mod art_prepare;
}

#[cfg(any(not(feature = "scoped-tests"), feature = "test-live"))]
mod live_visibility_owner_host {
    #[allow(unused_imports)]
    use crate::live_visibility_owner::*;
    #[allow(unused_imports)]
    use crate::live_window_target::{snapshot::Snapshot, Target};

    #[path = "../../live_visibility_runtime_tests.rs"]
    mod runtime_tests;
}

#[cfg(any(not(feature = "scoped-tests"), feature = "test-surface"))]
mod surface_result_binding_host {
    #[allow(unused_imports)]
    use crate::{
        live_relay_http::Persistence,
        surface_attach_runtime::{AdmissionError, Outcome, Request},
        surface_click_event::ClickEvent,
        surface_click_route::ClickRoute,
        surface_host_capabilities::{Input, Report, Runtime},
        surface_live_binding::Binding,
        surface_scene::Scene,
    };
    use otter_desktop_kit::host_apartment::Apartment;
    #[allow(unused_imports)]
    use otter_relay_loom::device_authorization_lease::{
        tests::{
            grant,
            mount_admission::{outcome, outcome_for},
        },
        Error, Grant, Lease,
    };
    use otter_surface_ui::surface_authorized_window::AuthorizedWindow;
    #[allow(unused_imports)]
    use std::sync::Arc;

    fn active_window(grant: &mut Grant) -> AuthorizedWindow {
        let lease = grant.lease("https://localhost:1234", 0).unwrap();
        let mut window = AuthorizedWindow::new(&outcome(), lease, 0, [200, 140]).unwrap();
        let mut owner = window.begin_activation(0).unwrap().unwrap();
        let state = crate::surface_live_binding::Lifecycle::Active;
        let revision = owner.begin(state).unwrap();
        let binding = owner.binding();
        owner
            .acknowledge(
                &serde_json::to_vec(&serde_json::json!({
                    "descriptor": {
                        "instanceId": binding.instance(),
                        "attachmentId": binding.attachment(),
                        "hookNodeId": binding.node(),
                        "deviceId": binding.device()
                    },
                    "lifecycle": "active",
                    "lifecycleRevision": revision
                }))
                .unwrap(),
                state,
                revision,
            )
            .unwrap();
        assert!(window.finish_activation(owner).is_ok());
        window.show(0).unwrap();
        window
    }

    fn event(window: &AuthorizedWindow) -> ClickEvent {
        let scene =
            Scene::parse(br#"{"id":"root","type":"view","events":{"click":"run"}}"#).unwrap();
        ClickRoute::new(&scene, Some("root"))
            .next()
            .unwrap()
            .encode(
                window.binding(),
                window.snapshot_revision(),
                Default::default(),
            )
            .unwrap()
    }

    #[path = "../../surface_result_binding_tests.rs"]
    mod result_binding;
}
