//! Local management channel for discovery manifests: fixed loopback, no proxies/redirects, bounded time/size, and no remote addresses.
use super::Error;
use crate::{device_request_cancel::Cancel, loom_media_target::Target};
use serde_json::Value;
use std::{io::Read, net::IpAddr, time::Duration};
use zeroize::Zeroizing;

pub(crate) struct Local {
    origin: String,
    token: Zeroizing<String>,
    agent: ureq::Agent,
}
impl Local {
    pub(crate) fn origin(&self) -> &str {
        &self.origin
    }

    pub(crate) fn same_authority(&self, other: &Self) -> bool {
        self.origin == other.origin && *self.token == *other.token
    }

    pub(crate) fn new(target: Target) -> Result<Self, Error> {
        let (origin, token) = target.local_control().map_err(|_| Error::LocalOnly)?;
        let mut url = url::Url::parse(origin).map_err(|_| Error::LocalOnly)?;
        // Pin localhost to loopback so DNS cannot take local-administrator credentials off-machine.
        if url.host_str() == Some("localhost") {
            url.set_host(Some("127.0.0.1"))
                .map_err(|_| Error::LocalOnly)?;
        }
        if !url.host_str().is_some_and(|host| {
            host.trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
        }) || token.is_empty()
            || token.len() > 8192
            || token.chars().any(char::is_control)
        {
            return Err(Error::LocalOnly);
        }
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .max_idle_connections(2)
            .max_idle_connections_per_host(2)
            .max_idle_age(Duration::from_secs(15))
            .max_response_header_size(16 * 1024)
            .timeout_global(Some(Duration::from_secs(2)))
            .build()
            .into();
        Ok(Self {
            origin: url.origin().ascii_serialization(),
            token: Zeroizing::new(token.into()),
            agent,
        })
    }
    pub(crate) fn request(
        &self,
        path: &str,
        body: Option<Value>,
        cancel: &Cancel,
    ) -> Result<Value, Error> {
        self.request_typed(path, body, cancel)
    }

    pub(crate) fn loom_identity(&self, cancel: &Cancel) -> Result<String, Error> {
        struct Identity {
            protocol_version: String,
            loom_id: String,
        }
        otter_core::impl_json_object! {
            for Identity (allow_unknown) {
                req "protocolVersion" => protocol_version: String,
                req "loomId" => loom_id: String,
            }
        }
        let identity: Identity = self.request_typed("/v1/otter/identity", None, cancel)?;
        if identity.protocol_version != "loom.connection.v1"
            || !crate::projection_delivery::share::loom_id(&identity.loom_id)
        {
            return Err(Error::Response);
        }
        Ok(identity.loom_id)
    }

    pub(crate) fn request_typed<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: Option<Value>,
        cancel: &Cancel,
    ) -> Result<T, Error> {
        let bytes = self.request_bytes(path, body)?;
        if cancel.is_stopped() {
            return Err(Error::Stopped);
        }
        crate::json_utf8::from_slice(&bytes).map_err(|_| Error::Response)
    }

    pub(crate) fn request_bytes(
        &self,
        path: &str,
        body: Option<Value>,
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        let url = format!("{}{path}", self.origin);
        let authorization = Zeroizing::new(format!("Bearer {}", &*self.token));
        let response = match body {
            Some(body) => self
                .agent
                .post(&url)
                .header("Authorization", &*authorization)
                .header("Content-Type", "application/json")
                .send(crate::json_utf8::to_string(&body).map_err(|_| Error::Response)?),
            None => self
                .agent
                .get(&url)
                .header("Authorization", &*authorization)
                .call(),
        };
        let mut response = response.map_err(|_| Error::LocalHttp)?;
        if !response.status().is_success() {
            return Err(Error::LocalHttp);
        }
        let mut bytes = Zeroizing::new(Vec::new());
        response
            .body_mut()
            .as_reader()
            .take(256 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::LocalHttp)?;
        if bytes.len() > 256 * 1024 {
            return Err(Error::Response);
        }
        Ok(bytes)
    }

    pub(crate) fn visual_context(
        &self,
        body: &[u8],
        cancel: &Cancel,
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        use otter_core::mcp_context_policy::{MAX_RECEIPT, MAX_REQUEST, ROUTE};
        if body.len() > MAX_REQUEST {
            return Err(Error::Response);
        }
        let (status, data) =
            self.post_once(ROUTE, body, MAX_RECEIPT, Duration::from_secs(10), cancel)?;
        if matches!(status, 401 | 403) {
            return Err(Error::DeviceDenied);
        }
        if !(200..300).contains(&status) {
            return Err(Error::LocalHttp);
        }
        Ok(data)
    }

    pub(crate) fn image_task(
        &self,
        route: crate::loom_image_task::Route,
        body: &[u8],
        cancel: &Cancel,
    ) -> Result<Zeroizing<Vec<u8>>, crate::loom_image_task::Fault> {
        use crate::loom_image_task::{Fault, Route};
        let (path, request, response) = route.limits();
        if body.len() > request {
            return Err(Fault::Limit);
        }
        let timeout = match route {
            // Loom may spend up to 90 seconds on synchronous planning or verification.
            Route::Polish => Duration::from_secs(95),
            _ => Duration::from_secs(10),
        };
        let (status, data) = self.post_once(path, body, response, timeout, cancel)?;
        match status {
            200..=299 => Ok(data),
            401 | 403 => Err(Fault::Denied),
            404 => Err(Fault::Unknown),
            409 => Err(Fault::Changed),
            413 | 429 => Err(Fault::Limit),
            500..=599 => Err(Fault::Offline),
            _ => Err(Fault::Invalid),
        }
    }

    fn post_once(
        &self,
        path: &'static str,
        body: &[u8],
        limit: usize,
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<(u16, Zeroizing<Vec<u8>>), Error> {
        use crate::{
            loom_bridge_stream::BridgeStream,
            loom_http_transport::{FixedAddress, Once},
        };
        use std::{
            net::{SocketAddr, TcpStream},
            time::Instant,
        };
        if cancel.is_stopped() {
            return Err(Error::Stopped);
        }
        let url = url::Url::parse(&self.origin).map_err(|_| Error::LocalOnly)?;
        let address = SocketAddr::new(
            url.host_str()
                .ok_or(Error::LocalOnly)?
                .trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .map_err(|_| Error::LocalOnly)?,
            url.port_or_known_default().ok_or(Error::LocalOnly)?,
        );
        let uri = format!("{}{path}", self.origin)
            .parse::<ureq::http::Uri>()
            .map_err(|_| Error::LocalOnly)?;
        let deadline = Instant::now() + timeout;
        let tcp = TcpStream::connect_timeout(&address, Duration::from_secs(2))
            .map_err(|_| Error::LocalHttp)?;
        let stream = BridgeStream::new(tcp, deadline).map_err(|_| Error::LocalHttp)?;
        cancel.install(stream.interrupt_handle().map_err(|_| Error::LocalHttp)?);
        let result = (|| {
            if cancel.is_stopped() {
                return Err(Error::Stopped);
            }
            let config = ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .max_idle_connections(0)
                .max_response_header_size(16 * 1024)
                .http_status_as_error(false)
                .build();
            let agent = ureq::Agent::with_parts(
                config,
                Once::local(uri.clone(), stream),
                FixedAddress(address),
            );
            let auth = Zeroizing::new(format!("Bearer {}", &*self.token));
            let request = ureq::http::Request::post(uri)
                .header("Authorization", &*auth)
                .header("Content-Type", "application/json")
                .header("Connection", "close")
                .body(body)
                .map_err(|_| Error::LocalHttp)?;
            let mut response = agent.run(request).map_err(|_| Error::LocalHttp)?;
            let status = response.status().as_u16();
            let mut bytes = Zeroizing::new(Vec::new());
            if !response.status().is_success() {
                return Ok((status, bytes));
            }
            if let Some(len) = response
                .headers()
                .get("content-length")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<usize>().ok())
            {
                if len > limit {
                    return Err(Error::Response);
                }
                bytes.try_reserve_exact(len).map_err(|_| Error::Response)?;
            }
            response
                .body_mut()
                .as_reader()
                .take(limit as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| Error::LocalHttp)?;
            if bytes.len() > limit {
                return Err(Error::Response);
            }
            Ok((status, bytes))
        })();
        cancel.clear();
        if cancel.is_stopped() {
            Err(Error::Stopped)
        } else {
            result
        }
    }
}
