//! Strict wire projection; validate again at the IPC boundary.
use super::*;
/// Encode a JSON value into a 4-byte LE length-prefixed IPC frame capped at `MAX_CLI_IPC_BYTES`.
pub fn encode_frame<T: Serialize>(value: &T) -> Result<Vec<u8>, &'static str> {
    let mut frame = vec![0; 4];
    crate::json_utf8::JsonByteLimit::vec(MAX_CLI_IPC_BYTES + 4, &mut frame)
        .write_json(value)
        .map_err(|e| {
            if e.is_io() {
                "cli_ipc_payload_too_large"
            } else {
                "cli_json_encode_failed"
            }
        })?;
    let len = (frame.len() - 4) as u32;
    frame[..4].copy_from_slice(&len.to_le_bytes());
    Ok(frame)
}

fn envelope(bytes: &[u8]) -> Result<Value, &'static str> {
    if bytes.is_empty() || bytes.len() > MAX_CLI_IPC_BYTES {
        return Err("cli_ipc_payload_size_invalid");
    }
    // Validate unique top-level keys before projecting into Value (which keeps the last duplicate).
    let text = crate::json_utf8::validate_utf8(bytes).map_err(|_| "cli_invalid_json")?;
    crate::session_json_fields::fields(text).map_err(|_| "cli_invalid_json")?;
    serde_json::from_str(text).map_err(|_| "cli_invalid_json")
}

/// Strict `deny_unknown` decoder for inbound `CliRequest` JSON payloads.
pub fn decode_request(bytes: &[u8]) -> Result<CliRequest, &'static str> {
    let value = envelope(bytes)?;
    let map = value.as_object().ok_or("cli_request_must_be_object")?;
    let cmd = map
        .get("cmd")
        .and_then(Value::as_str)
        .ok_or("cli_missing_cmd")?;
    let check_keys = |allowed: &[&str]| -> Result<(), &'static str> {
        for key in map.keys() {
            if key != "cmd" && !allowed.contains(&key.as_str()) {
                return Err("cli_unknown_field");
            }
        }
        Ok(())
    };
    let req = match cmd {
        "capture" => {
            check_keys(&[
                "mode",
                "copy",
                "quickAccess",
                "ocr",
                "redact",
                "out",
                "json",
            ])?;
            let mode_str = map
                .get("mode")
                .and_then(Value::as_str)
                .ok_or("cli_missing_mode")?;
            let mode = match mode_str {
                "region" => CaptureMode::Region,
                "window" => CaptureMode::Window,
                "screen" => CaptureMode::Screen,
                "last" => CaptureMode::Last,
                _ => return Err("cli_invalid_capture_mode"),
            };
            let b = |k: &str| -> Result<bool, &'static str> {
                match map.get(k) {
                    None => Ok(false),
                    Some(Value::Bool(v)) => Ok(*v),
                    Some(_) => Err("cli_invalid_bool"),
                }
            };
            let out = match map.get("out") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => return Err("cli_invalid_out"),
            };
            CliRequest::Capture(CaptureReq {
                mode,
                copy: b("copy")?,
                quick_access: b("quickAccess")?,
                ocr: b("ocr")?,
                redact: b("redact")?,
                out,
                json: b("json")?,
            })
        }
        "pin" => {
            check_keys(&["imagePath", "group", "x", "y", "json"])?;
            let image_path = map
                .get("imagePath")
                .and_then(Value::as_str)
                .ok_or("cli_missing_image_path")?
                .to_owned();
            let group = match map.get("group") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                Some(_) => return Err("cli_invalid_group"),
            };
            let coord = |k: &str| -> Result<Option<i32>, &'static str> {
                match map.get(k) {
                    None | Some(Value::Null) => Ok(None),
                    Some(Value::Number(n)) => n
                        .as_i64()
                        .and_then(|v| i32::try_from(v).ok())
                        .map(Some)
                        .ok_or("cli_invalid_coord"),
                    Some(_) => Err("cli_invalid_coord"),
                }
            };
            let json = match map.get("json") {
                None => false,
                Some(Value::Bool(v)) => *v,
                Some(_) => return Err("cli_invalid_bool"),
            };
            CliRequest::Pin(PinReq {
                image_path,
                group,
                x: coord("x")?,
                y: coord("y")?,
                json,
            })
        }
        "ocr" => {
            check_keys(&["imagePath", "json"])?;
            let image_path = map
                .get("imagePath")
                .and_then(Value::as_str)
                .ok_or("cli_missing_image_path")?
                .to_owned();
            let json = match map.get("json") {
                None => false,
                Some(Value::Bool(v)) => *v,
                Some(_) => return Err("cli_invalid_bool"),
            };
            CliRequest::Ocr(OcrReq { image_path, json })
        }
        "history" => {
            check_keys(&["search", "limit", "json"])?;
            let search = map
                .get("search")
                .and_then(Value::as_str)
                .ok_or("cli_invalid_search_query")?
                .to_owned();
            let limit = match map.get("limit") {
                None => DEFAULT_HISTORY_LIMIT,
                Some(Value::Number(n)) => n
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or("cli_invalid_history_limit")?,
                Some(_) => return Err("cli_invalid_history_limit"),
            };
            let json = match map.get("json") {
                None => false,
                Some(Value::Bool(v)) => *v,
                Some(_) => return Err("cli_invalid_bool"),
            };
            CliRequest::History(HistoryReq {
                search,
                limit,
                json,
            })
        }
        _ => return Err("cli_unknown_cmd"),
    };
    req.validate()?;
    Ok(req)
}

/// Strict `deny_unknown` decoder for `CliResponse` JSON payloads.
pub fn decode_response(bytes: &[u8]) -> Result<CliResponse, &'static str> {
    let value = envelope(bytes)?;
    let map = value.as_object().ok_or("cli_response_must_be_object")?;
    for key in map.keys() {
        if !matches!(
            key.as_str(),
            "ok" | "exitCode" | "errorCode" | "message" | "data"
        ) {
            return Err("cli_unknown_response_field");
        }
    }
    let ok = map
        .get("ok")
        .and_then(Value::as_bool)
        .ok_or("cli_missing_ok")?;
    let exit_code = map
        .get("exitCode")
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .ok_or("cli_missing_exit_code")?;
    let error_code = match map.get("errorCode") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return Err("cli_invalid_error_code"),
    };
    let message = match map.get("message") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return Err("cli_invalid_message"),
    };
    let data = map.get("data").cloned();
    if !(EXIT_OK..=E_PRIVACY_POLICY_BLOCKED).contains(&exit_code)
        || ok != (exit_code == EXIT_OK)
        || ok == error_code.is_some()
        || (exit_code == E_PRIVACY_POLICY_BLOCKED)
            != (error_code.as_deref() == Some("E_PRIVACY_POLICY_BLOCKED"))
    {
        return Err("cli_invalid_status");
    }
    Ok(CliResponse {
        ok,
        exit_code,
        error_code,
        message,
        data,
    })
}
