//! Loom workflow-control request encoding; borrow large snapshot fields without sending or inferring connection permission.
use super::{check, Error};
use std::sync::atomic::AtomicBool;

pub(super) fn validate_request_id(id: &str) -> Result<(), Error> {
    if id.is_empty() || id.len() > 256 || id.chars().any(char::is_control) {
        Err(Error::RequestIdentity)
    } else {
        Ok(())
    }
}
pub(super) fn request<T: serde::Serialize>(
    workflow: &str,
    snapshot: &T,
    request_id: &str,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Error> {
    check(cancel)?;
    validate_request_id(request_id)?;
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Params<'a, T> {
        request_id: &'a str,
        workflow_id: &'a str,
        snapshot: &'a T,
    }
    #[derive(serde::Serialize)]
    struct Request<'a, T> {
        method: &'static str,
        params: Params<'a, T>,
    }
    encode(
        &Request {
            method: "loom.hook.workflow.sync",
            params: Params {
                request_id,
                workflow_id: workflow,
                snapshot,
            },
        },
        limit,
        cancel,
    )
}
pub(super) fn encode<T: serde::Serialize>(
    value: &T,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Error> {
    check(cancel)?;
    let mut bytes = Vec::new();
    let cap = limit.min(crate::session_document::MAX_SESSION_BYTES);
    let encoded =
        crate::json_utf8::JsonByteLimit::vec_cancellable(cap, &mut bytes, cancel).write_json(value);
    check(cancel)?;
    encoded.map_err(|_| Error::Budget)?;
    Ok(bytes)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_workflow_wire_tests.rs"]
mod tests;
