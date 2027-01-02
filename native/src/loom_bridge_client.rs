//! Host facade over `otter_relay_loom::loom_bridge_client` preserving desktop-coupled test submodules.
pub use otter_relay_loom::loom_bridge_client::{connect, BridgeSocket, Error};

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    #[allow(unused_imports)]
    use crate::{loom_bridge_identity::Identity, loom_bridge_stream::BridgeStream};
    pub use otter_relay_loom::loom_bridge_client::tests::fixture;
    #[allow(unused_imports)]
    use rustls::{ServerConfig, ServerConnection, StreamOwned};
    #[allow(unused_imports)]
    use std::{
        io::Read,
        net::TcpListener,
        sync::Arc,
        thread,
        time::{Duration, Instant},
    };

    #[cfg(any(not(feature = "scoped-tests"), feature = "test-loom"))]
    #[path = "../../loom_control_exchange_tests.rs"]
    mod control_exchange;
    #[cfg(windows)]
    #[path = "../../loom_execution_job_tests.rs"]
    pub(crate) mod execution_job;
    #[cfg(windows)]
    #[path = "../../loom_fragmented_session_tests.rs"]
    mod fragmented_session;
    #[cfg(any(not(feature = "scoped-tests"), feature = "test-loom"))]
    #[path = "../../loom_handshake_exchange_tests.rs"]
    mod handshake_exchange;
    #[cfg(windows)]
    #[path = "../../loom_session_tests.rs"]
    mod session;
    #[cfg(all(windows, any(not(feature = "scoped-tests"), feature = "test-save")))]
    #[path = "../../loom_workflow_sync_tests.rs"]
    mod workflow_sync;
}
