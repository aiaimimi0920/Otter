//! Relay session, surface resource, and shutdown test suites relocated from host_relay_tests into otter-relay-ui.
#[cfg(test)]
mod live_relay_control_runtime_host {
    #[allow(unused_imports)]
    use crate::{
        device_authorization_lease::Grant,
        live_relay_control_owner::Error as OwnerError,
        live_relay_control_runtime::{Exit, Runtime, Target},
    };
    #[allow(unused_imports)]
    use otter_relay_loom::device_session_client::tests::live_control::{
        control_runtime::{joined, playback, target, wait},
        history, snapshot,
    };
    #[allow(unused_imports)]
    use otter_relay_loom::device_session_client::tests::{
        accept, fixture, fixture_with_host, reply, request, request_result, session,
    };
    #[allow(unused_imports)]
    use rustls::{ServerConfig, ServerConnection, StreamOwned};
    #[allow(unused_imports)]
    use std::{
        io::{self, Read, Write},
        net::TcpListener,
        os::windows::io::{AsRawHandle, BorrowedHandle},
        sync::Arc,
        time::{Duration, Instant},
    };
    #[allow(unused_imports)]
    use windows::Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        System::Threading::WaitForSingleObject,
    };

    #[path = "../../live_relay_desktop_session_tests.rs"]
    mod desktop_session;
    #[path = "../../live_relay_media_terminal_tests.rs"]
    mod media_terminal;
}

#[cfg(test)]
mod surface_resource_host {
    #[allow(unused_imports)]
    use crate::{
        device_request_cancel::Cancel,
        live_relay_http::{Control, Error as LiveError, MountedSurface, ResourceError},
        surface_live_binding::Binding,
    };
    #[allow(unused_imports)]
    use otter_relay_loom::device_session_client::tests::live_control::surface_binding::{
        binding, mounted,
        resource::{clock, image, mutate},
    };
    #[allow(unused_imports)]
    use otter_relay_loom::device_session_client::tests::{
        accept, fixture, fixture_with_host, reply, request, request_result, session,
    };
    #[allow(unused_imports)]
    use rustls::{ServerConfig, ServerConnection, StreamOwned};
    #[allow(unused_imports)]
    use sha2::{Digest, Sha256};
    #[allow(unused_imports)]
    use std::{
        io::{self, Read, Write},
        net::TcpListener,
        sync::Arc,
        time::{Duration, Instant},
    };

    #[path = "../../surface_javascript_resource_tests.rs"]
    mod javascript;
    #[path = "../../surface_resource_runtime_tests.rs"]
    mod runtime;
}

#[cfg(test)]
mod surface_shutdown_host {
    #[allow(unused_imports)]
    use crate::{
        live_relay_http::Persistence,
        surface_attach_runtime::{AdmissionError, Outcome, Request},
        surface_authorized_window::AuthorizedWindow,
        surface_host_capabilities::{Input, Report, Runtime},
        surface_live_binding::Binding,
        Apartment,
    };
    #[allow(unused_imports)]
    use otter_relay_loom::device_authorization_lease::{
        tests::{
            grant,
            mount_admission::{outcome, outcome_for},
        },
        Error, Grant, Lease,
    };
    #[allow(unused_imports)]
    use std::sync::Arc;

    #[path = "../../surface_shutdown_tests.rs"]
    mod shutdown;
}
