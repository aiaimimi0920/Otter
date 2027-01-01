//! Extension handshake/authorization responses and catalog pushes; fixed total deadline, with completion allowed only by matching requestId responses.
use super::*;
use serde::Deserialize;
use serde_json::{value::RawValue, Value};
use tungstenite::Message;
pub(super) const MAX_BYTES: usize = 64 * 1024 * 1024;
fn default_null_raw() -> Box<RawValue> {
    RawValue::from_string("null".into()).unwrap()
}
struct Response {
    protocol: String,
    api_version: String,
    request_id: String,
    status: String,
    data: Box<RawValue>,
    error: Option<Remote>,
}
otter_core::impl_json_object! {
    for Response (allow_unknown) {
        req "protocol" => protocol: String,
        req "apiVersion" => api_version: String,
        req "requestId" => request_id: String,
        req "status" => status: String,
        def "data" => data: Box<RawValue> [default default_null_raw()],
        def "error" => error: Option<Remote> [with remote_error],
    }
}
struct Remote {
    code: String,
    message: String,
}
otter_core::impl_json_object! {
    for Remote (allow_unknown) {
        req "code" => code: String,
        req "message" => message: String,
    }
}
fn remote_error<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Remote>, D::Error> {
    Remote::deserialize(d).map(Some)
}
pub(super) fn handshake(value: &Value) -> Result<(String, Snapshot, bool), Error> {
    let id = value["sessionId"]
        .as_str()
        .filter(|id| catalog::text(id, 384))
        .ok_or(Error::Wire)?;
    let features = value["features"]
        .as_array()
        .filter(|features| features.len() <= 32)
        .ok_or(Error::Wire)?;
    if features
        .iter()
        .any(|f| !f.as_str().is_some_and(|s| catalog::text(s, 128)))
    {
        return Err(Error::Wire);
    }
    if [
        "contribution.snapshot",
        "command.invoke",
        "resource.authorization.v1",
    ]
    .iter()
    .any(|f| !features.iter().any(|v| v == f))
    {
        return Err(Error::Unsupported);
    }
    let bytes = crate::json_utf8::to_vec(value.get("snapshot").ok_or(Error::Wire)?)
        .map_err(|_| Error::Wire)?;
    Ok((
        id.into(),
        Snapshot::parse(&bytes).map_err(Error::Snapshot)?,
        features.iter().any(|f| f == "ocr-text.v1"),
    ))
}
fn response(
    value: &str,
    expected: &str,
    snapshot: &mut Option<Arc<Snapshot>>,
) -> Result<Option<Box<RawValue>>, Error> {
    use std::borrow::Cow;
    struct SnapshotParams<'a> {
        snapshot: Option<&'a RawValue>,
    }
    otter_core::impl_json_object! {
        for SnapshotParams<'a> (allow_unknown) {
            def "snapshot" => snapshot: Option<&'a RawValue>,
        }
    }
    struct Header<'a> {
        protocol: Option<Cow<'a, str>>,
        method: Option<Cow<'a, str>>,
        api_version: Option<Cow<'a, str>>,
        request_id: Option<Cow<'a, str>>,
        params: Option<SnapshotParams<'a>>,
    }
    otter_core::impl_json_object! {
        for Header<'a> (allow_unknown) {
            def "protocol" => protocol: Option<Cow<'a, str>> [seed otter_core::json_obj::BorrowOptCow::new()],
            def "method" => method: Option<Cow<'a, str>> [seed otter_core::json_obj::BorrowOptCow::new()],
            def "apiVersion" => api_version: Option<Cow<'a, str>> [seed otter_core::json_obj::BorrowOptCow::new()],
            def "requestId" => request_id: Option<Cow<'a, str>> [seed otter_core::json_obj::BorrowOptCow::new()],
            def "params" => params: Option<SnapshotParams<'a>>,
        }
    }
    let envelope: Header<'_> = serde_json::from_str(value).map_err(|_| Error::Wire)?;
    if envelope.protocol.as_deref() == Some(catalog::PROTOCOL)
        && envelope.method.as_deref() == Some("loom.extension.snapshot.updated")
    {
        if envelope.api_version.as_deref() != Some(catalog::API) {
            return Err(Error::Unsupported);
        }
        if let Some(previous) = snapshot.as_ref() {
            let raw = envelope
                .params
                .and_then(|p| p.snapshot)
                .map(RawValue::get)
                .unwrap_or("null");
            let next = Snapshot::parse(raw.as_bytes()).map_err(Error::Snapshot)?;
            if next.generation() > previous.generation() {
                *snapshot = Some(Arc::new(next));
            }
        }
        return Ok(None);
    }
    if envelope.request_id.as_deref() != Some(expected) {
        return Ok(None);
    }
    let response: Response = serde_json::from_str(value).map_err(|_| Error::Wire)?;
    if response.protocol != catalog::PROTOCOL
        || response.api_version != catalog::API
        || !catalog::text(&response.request_id, 384)
        || !matches!(response.status.as_str(), "succeeded" | "failed")
    {
        return Err(Error::Wire);
    }
    if let Some(error) = response.error.as_ref() {
        if !catalog::text(&error.code, 128) || !catalog::text(&error.message, 4096) {
            return Err(Error::Wire);
        }
    }
    if response.status == "failed" {
        return match response.error {
            Some(error) => Err(Error::Remote {
                code: error.code,
                message: error.message,
            }),
            None => Err(Error::Denied),
        };
    }
    Ok(Some(response.data))
}
pub(super) fn exchange(
    socket: &mut BridgeSocket,
    snapshot: &mut Option<Arc<Snapshot>>,
    id: &str,
    request: Value,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Value, Error> {
    let deadline = Instant::now() + timeout;
    let text = crate::json_utf8::to_string(&request).map_err(|_| Error::Wire)?;
    exchange_text(socket, snapshot, id, text, deadline, cancel)
}
pub(super) fn exchange_text(
    socket: &mut BridgeSocket,
    snapshot: &mut Option<Arc<Snapshot>>,
    id: &str,
    request: String,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Value, Error> {
    let raw = exchange_text_raw(socket, snapshot, id, request, deadline, cancel)?;
    serde_json::from_str(raw.get()).map_err(|_| Error::Wire)
}
pub(super) fn exchange_text_raw(
    socket: &mut BridgeSocket,
    snapshot: &mut Option<Arc<Snapshot>>,
    id: &str,
    request: String,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Box<RawValue>, Error> {
    if request.len() > MAX_BYTES {
        return Err(Error::Limit);
    }
    remaining(socket, deadline, Duration::from_secs(3), cancel)?;
    socket
        .send(Message::Text(request))
        .map_err(|_| transport_error(cancel))?;
    loop {
        if let Some(data) = receive(
            socket,
            snapshot,
            id,
            deadline,
            Duration::from_millis(250),
            cancel,
        )? {
            return Ok(data);
        }
    }
}

pub(super) fn wait_update(
    socket: &mut BridgeSocket,
    snapshot: &mut Option<Arc<Snapshot>>,
    cancel: &AtomicBool,
) -> Result<(), Error> {
    let generation = snapshot.as_ref().ok_or(Error::Closed)?.generation();
    loop {
        // Idle is not RPC timeout; this is a bounded single-read budget, without keepalives or UI timers.
        let timeout = Duration::from_secs(30);
        receive(
            socket,
            snapshot,
            "",
            Instant::now() + timeout,
            timeout,
            cancel,
        )?;
        if snapshot
            .as_ref()
            .is_some_and(|next| next.generation() != generation)
        {
            return Ok(());
        }
    }
}
fn receive(
    socket: &mut BridgeSocket,
    snapshot: &mut Option<Arc<Snapshot>>,
    id: &str,
    deadline: Instant,
    read_cap: Duration,
    cancel: &AtomicBool,
) -> Result<Option<Box<RawValue>>, Error> {
    remaining(socket, deadline, read_cap, cancel)?;
    match socket.read() {
        Ok(Message::Text(text)) => {
            let value = response(&text, id, snapshot)?;
            remaining(socket, deadline, read_cap, cancel)?;
            Ok(value)
        }
        Ok(Message::Ping(_)) => {
            remaining(socket, deadline, Duration::from_secs(1), cancel)?;
            socket.flush().map_err(|_| transport_error(cancel))?;
            Ok(None)
        }
        Ok(Message::Close(_)) => Err(transport_error(cancel)),
        Ok(_) => Ok(None),
        Err(tungstenite::Error::Io(error))
            if matches!(
                error.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) =>
        {
            Ok(None)
        }
        Err(tungstenite::Error::Capacity(_)) => Err(Error::Limit),
        Err(_) => Err(transport_error(cancel)),
    }
}
