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
mod surface_authorized_window_host {
    #[allow(unused_imports)]
    use crate::{
        live_relay_http::Persistence,
        surface_attach_runtime::{AdmissionError, Outcome, Request},
        surface_host_capabilities::{Input, Report, Runtime},
        surface_live_binding::Binding,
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

    #[path = "../../surface_authorized_window_tests.rs"]
    mod authorized_window;
}

#[cfg(any(not(feature = "scoped-tests"), feature = "test-surface"))]
mod surface_decision_runtime_host {
    #[allow(unused_imports)]
    use crate::{
        device_request_cancel::Cancel,
        live_relay_http::{Control, ConvergenceError, DecisionSubmitError, Error as LiveError},
        surface_action_ack::Ack,
        surface_click_event::ClickEvent,
        surface_confirmation::{Choice, Decision, Request as Prompt},
        surface_lifecycle_owner::Owner,
    };
    #[allow(unused_imports)]
    use otter_relay_loom::device_session_client::tests::live_control::surface_binding::{
        binding,
        event::{
            active,
            convergence::{ack, confirmations::decisions::decision, snapshot},
            event,
        },
        mounted,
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
        sync::Arc,
        time::{Duration, Instant},
    };

    #[path = "../../surface_decision_runtime_tests.rs"]
    mod runtime;
}

#[cfg(any(not(feature = "scoped-tests"), feature = "test-surface"))]
mod surface_event_batch_runtime_host {
    #[allow(unused_imports)]
    use crate::{
        device_request_cancel::Cancel,
        live_relay_http::{BatchError, BatchStop, Control, Error as LiveError},
        surface_click_event::ClickEvent,
        surface_lifecycle_owner::Owner,
    };
    #[allow(unused_imports)]
    use otter_relay_loom::device_session_client::tests::live_control::surface_binding::{
        binding,
        event::{active, event},
        mounted,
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
        sync::Arc,
        time::{Duration, Instant},
    };

    #[path = "../../surface_event_batch_runtime_tests.rs"]
    mod runtime;
}

#[cfg(any(not(feature = "scoped-tests"), feature = "test-surface"))]
mod surface_form_attach_host {
    #[allow(unused_imports)]
    use crate::{
        device_authorization_lease::Grant,
        device_request_cancel::Cancel,
        live_relay_http::{Control, Error as LiveError, Persistence},
        surface_attach_runtime::{Error as JobError, Job, Request as AttachRequest},
        surface_host_capabilities::{Input, Report, Runtime},
        surface_live_binding::Binding,
    };
    #[allow(unused_imports)]
    use otter_relay_loom::device_session_client::tests::live_control::surface_binding::{
        attach_runtime::{request_data, wait},
        binding, mounted,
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
        os::windows::io::AsRawHandle,
        sync::Arc,
        time::{Duration, Instant},
    };
    #[allow(unused_imports)]
    use windows::Win32::System::Threading::WaitForSingleObject;

    #[path = "../../surface_form_attach_tests.rs"]
    mod forms;
}

#[cfg(any(not(feature = "scoped-tests"), feature = "test-surface"))]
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

#[cfg(any(not(feature = "scoped-tests"), feature = "test-surface"))]
mod surface_recovery_record_host {
    #[allow(unused_imports)]
    use crate::surface_recovery_record::*;

    #[path = "../../surface_recovery_record_tests.rs"]
    mod tests;
}

#[cfg(any(not(feature = "scoped-tests"), feature = "test-surface"))]
mod tile_host {
    #[allow(unused_imports)]
    use crate::{device_session_client::*, loom_bridge_stream::BridgeStream};
    #[allow(unused_imports)]
    use otter_relay_loom::device_session_client::tests::{
        accept, fixture, fixture_with_host, fixture_with_pem, reply, reply_result, request,
        request_result, session,
    };
    #[allow(unused_imports)]
    use rustls::{ServerConfig, ServerConnection, StreamOwned};
    #[allow(unused_imports)]
    use std::{
        io::{self, Read, Write},
        net::TcpListener,
        sync::{atomic::AtomicBool, Arc},
        time::{Duration, Instant},
    };

    #[path = "../../tile_http_tests.rs"]
    mod tile;
    #[path = "../../tile_surface_isolation_tests.rs"]
    mod tile_isolation;
}
