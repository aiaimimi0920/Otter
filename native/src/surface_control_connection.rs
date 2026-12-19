//! Shared connection configuration and revocation-checked client preparation for Surface background workers.
//! Centralizes TLS/client setup outside per-worker `catch_unwind` closures so Fat LTO does not inline
//! nine copies of client preparation and destructor chains into separate thread entry frames.
use crate::{
    device_authorization_config::{Config, Error as PrepareError},
    device_authorization_lease::Lease,
    device_session_client::Client,
};

pub(crate) enum Connection {
    Configured(Config),
    Prepared(Client),
}

impl Connection {
    pub(crate) fn origin(&self) -> &str {
        match self {
            Self::Configured(c) => c.origin(),
            Self::Prepared(c) => c.origin(),
        }
    }

    /// Returns `Err(None)` when the lease is already revoked, or `Err(Some(e))` on client preparation failure.
    #[inline(never)]
    pub(crate) fn into_client(self, lease: &Lease) -> Result<Client, Option<PrepareError>> {
        if lease.is_revoked() {
            return Err(None);
        }
        match self {
            Self::Prepared(client) => Ok(client),
            Self::Configured(config) => lease.prepare_client(&config).map_err(Some),
        }
    }
}
