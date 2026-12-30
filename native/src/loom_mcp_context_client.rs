//! Consent targets are frozen by origin, Loom identity, and existing authority. No fallback, discovery broadcast or pairing on send.
use crate::{
    device_identity_store::Store,
    device_request_cancel::Cancel,
    device_session_client::Request,
    loom_discovery,
    loom_local_connection::{http::Local, Error},
    loom_mcp_context_protocol::{self as protocol, Push},
    loom_remote_connection::Document,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use otter_core::mcp_context_policy::{MAX_RECEIPT, ROUTE};
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub(crate) enum Target {
    Local { transport: Local, loom_id: String },
    Remote(Document),
}
impl Target {
    pub(crate) fn origin(&self) -> &str {
        match self {
            Self::Local { transport, .. } => transport.origin(),
            Self::Remote(document) => &document.origin,
        }
    }

    pub(crate) fn loom_id(&self) -> &str {
        match self {
            Self::Local { loom_id, .. } => loom_id,
            Self::Remote(document) => &document.loom_id,
        }
    }

    pub(crate) fn local(&self) -> bool {
        matches!(self, Self::Local { .. })
    }

    pub(crate) fn discover(
        profile: &Path,
        selected: Option<(&str, &str)>,
        cancel: &Cancel,
    ) -> Result<Self, Error> {
        // Preserve local-first discovery and the existing remote authority checks. Never retry a send.
        Self::local_target(cancel).or_else(|error| {
            if selected.is_none() {
                return Err(error);
            }
            Self::remote_target(profile, selected)?.ok_or(Error::DeviceDenied)
        })
    }

    fn local_target(cancel: &Cancel) -> Result<Self, Error> {
        let transport = local_transport()?;
        let loom_id = local_identity(&transport, cancel)?;
        Ok(Self::Local { transport, loom_id })
    }

    fn remote_target(
        profile: &Path,
        selected: Option<(&str, &str)>,
    ) -> Result<Option<Self>, Error> {
        let Some((origin, loom_id)) = selected else {
            return Ok(None);
        };
        Ok(Document::load(profile)?
            .filter(|remote| {
                remote.origin == origin
                    && remote.loom_id == loom_id
                    && !remote.certificate_pem.is_empty()
                    && remote.device_id.is_some()
            })
            .map(Self::Remote))
    }

    pub(crate) fn list(
        profile: &Path,
        selected: Option<(&str, &str)>,
        cancel: &Cancel,
    ) -> Vec<Self> {
        let mut targets = Vec::with_capacity(2);
        if let Ok(local) = Self::local_target(cancel) {
            targets.push(local);
        }
        if let Ok(Some(remote)) = Self::remote_target(profile, selected) {
            targets.push(remote);
        }
        targets
    }

    pub(crate) fn send(
        &self,
        profile: &Path,
        push: Push,
        cancel: &Cancel,
    ) -> Result<String, Error> {
        if cancel.is_stopped() {
            return Err(Error::Stopped);
        }
        let id = protocol::request_id().map_err(|_| Error::Response)?;
        let wire = push.encode(&id).ok_or(Error::Response)?;
        let response = match self {
            Self::Local { transport, loom_id } => {
                let checked = local_transport()?;
                if !transport.same_authority(&checked)
                    || local_identity(&checked, cancel)? != *loom_id
                {
                    return Err(Error::DeviceDenied);
                }
                checked.visual_context(&wire.body, cancel)?
            }
            Self::Remote(document) => send_remote(document, profile, &wire.body, cancel)?,
        };
        if cancel.is_stopped() {
            return Err(Error::Stopped);
        }
        protocol::receipt(
            &response,
            self.loom_id(),
            &push.digest,
            push.lease,
            protocol::now().ok_or(Error::Response)?,
        )
        .ok_or(Error::Response)
    }
}

fn local_transport() -> Result<Local, Error> {
    Local::new(
        loom_discovery::Config::from_env()
            .load_media()
            .map_err(|error| match error {
                loom_discovery::Error::NotFound
                    if crate::elevation_status::allows_desktop_integrations() =>
                {
                    Error::Discovery
                }
                loom_discovery::Error::NotFound | loom_discovery::Error::Disabled => {
                    Error::DeviceDenied
                }
                _ => Error::Response,
            })?,
    )
}

fn local_identity(local: &Local, cancel: &Cancel) -> Result<String, Error> {
    local.loom_identity(cancel)
}

fn send_remote(
    document: &Document,
    profile: &Path,
    bytes: &[u8],
    cancel: &Cancel,
) -> Result<zeroize::Zeroizing<Vec<u8>>, Error> {
    if Document::load(profile)?.as_ref() != Some(document) {
        return Err(Error::DeviceDenied);
    }
    let store = Store::new(profile).map_err(|_| Error::Store)?;
    let loaded = store.load_existing().map_err(|_| Error::DeviceDenied)?;
    if loaded.identity().device_id() != document.device_id.as_deref()
        || document.device_id.is_none()
    {
        return Err(Error::DeviceDenied);
    }
    let client = document.pinned_client(cancel)?;
    // Existing association only; mint a short-lived scoped Device session using
    // the ordinary challenge path. Never register, re-pair, or change profile.
    let session = client.issue_once(loaded.identity(), cancel.flag(), |s| cancel.install(s));
    cancel.clear();
    let session = session.map_err(Error::Session)?;
    if Document::load(profile)?.as_ref() != Some(document) || cancel.is_stopped() {
        return Err(Error::DeviceDenied);
    }
    let token = session
        .token_for(client.origin(), protocol::now().ok_or(Error::Response)?)
        .map_err(|_| Error::DeviceDenied)?;
    let mut nonce = [0u8; 24];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| Error::Response)?;
    let nonce = URL_SAFE_NO_PAD.encode(nonce);
    let result = client.exchange(
        Request {
            method: "POST",
            path: ROUTE,
            body: bytes,
            device: Some((token, &nonce)),
            limit: MAX_RECEIPT,
        },
        cancel.flag(),
        &mut |s| cancel.install(s),
        Instant::now() + Duration::from_secs(10),
    );
    cancel.clear();
    let (status, body) = result.map_err(Error::Session)?;
    if status != 201 && status != 200 {
        return Err(if matches!(status, 401 | 403) {
            Error::DeviceDenied
        } else {
            Error::Response
        });
    }
    session
        .token_for(client.origin(), protocol::now().ok_or(Error::Response)?)
        .map_err(|_| Error::DeviceDenied)?;
    Ok(body)
}
