//! Pinned synthetic fixture origin. No DNS, redirects, proxy, fallback profile,
//! credential discovery, resume cursor or reconnect. Production UI cannot mint this target.
use super::{Board, Offer, Snapshot, Socket, PROFILE};
use std::{
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};
use tungstenite::{client::IntoClientRequest, http::HeaderValue};

pub(super) struct Target {
    port: u16,
    session: String,
    source: String,
    viewer: String,
    state: Snapshot,
    screen: [i64; 4],
}
impl Target {
    #[cfg(test)]
    pub(super) fn fixture(
        port: u16,
        session: &str,
        source: &str,
        viewer: &str,
        snapshot: &serde_json::Value,
    ) -> Option<Self> {
        let state = Snapshot::parse(&serde_json::to_vec(snapshot).ok()?, session).ok()?;
        let session_info = &snapshot["session"];
        let r = &session_info["sourceRegion"];
        let stream = &session_info["frameStream"];
        let screen = [
            r["x"].as_i64()?,
            r["y"].as_i64()?,
            r["width"].as_i64()?,
            r["height"].as_i64()?,
        ];
        if port == 0
            || session_info["regionAnchor"] != "screen"
            || screen[2] <= 0
            || screen[3] <= 0
            || stream["width"].as_i64()? != screen[2]
            || stream["height"].as_i64()? != screen[3]
            || snapshot["directView"] != true
            || snapshot["session"]["sourceKind"] != "region"
            || state.identity().source_device() != source
            || state.sole_viewer() != Some(viewer)
            || viewer == source
        {
            return None;
        }
        Some(Self {
            port,
            session: session.into(),
            source: source.into(),
            viewer: viewer.into(),
            state,
            screen,
        })
    }
    pub(super) fn offer(&self, board: &Board, token: &str) -> Option<Offer> {
        let r = board.region.as_ref()?.selection.screen();
        if self.screen
            != [
                i64::from(r.left),
                i64::from(r.top),
                i64::from(r.right) - i64::from(r.left),
                i64::from(r.bottom) - i64::from(r.top),
            ]
        {
            return None;
        }
        Offer::read(
            self.dial(token, false)?,
            board,
            &self.state,
            &self.source,
            &self.viewer,
        )
    }
    pub(super) fn dial(&self, token: &str, viewer: bool) -> Option<Socket> {
        if token.is_empty() || token.len() > 8192 || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return None;
        }
        let ip = Ipv4Addr::LOCALHOST;
        let mut url =
            url::Url::parse(&format!("ws://{ip}:{}/v1/live/protected-media", self.port)).ok()?;
        url.query_pairs_mut()
            .append_pair("sessionId", &self.session)
            .append_pair("role", if viewer { "viewer" } else { "source" });
        let mut req = url.as_str().into_client_request().ok()?;
        let h = req.headers_mut();
        h.insert("sec-websocket-protocol", HeaderValue::from_static(PROFILE));
        let mut auth = HeaderValue::from_str(&format!("Device {token}")).ok()?;
        auth.set_sensitive(true);
        h.insert("authorization", auth);
        use ring::rand::{SecureRandom, SystemRandom};
        let mut nonce = [0u8; 16];
        SystemRandom::new().fill(&mut nonce).ok()?;
        h.insert(
            "x-loom-device-nonce",
            UuidDisplay::from_bytes(nonce).to_string().parse().ok()?,
        );
        let timeout = Duration::from_secs(2);
        let tcp = TcpStream::connect_timeout(&(ip, self.port).into(), timeout).ok()?;
        tcp.set_read_timeout(Some(timeout)).ok()?;
        tcp.set_write_timeout(Some(timeout)).ok()?;
        let (ws, res) = tungstenite::client::client_with_config(
            req,
            tcp,
            Some(tungstenite::protocol::WebSocketConfig {
                max_message_size: Some(if viewer { super::LIMIT + 64 } else { 256 }),
                max_frame_size: Some(if viewer { super::LIMIT + 64 } else { 256 }),
                ..Default::default()
            }),
        )
        .ok()?;
        (res.headers()
            .get_all("sec-websocket-protocol")
            .iter()
            .count()
            == 1
            && res.headers().get("sec-websocket-protocol")?.as_bytes() == PROFILE.as_bytes())
        .then_some(ws)
    }
}
use uuid::Uuid as UuidDisplay;
