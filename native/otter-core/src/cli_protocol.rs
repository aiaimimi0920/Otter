//! Bounded JSON IPC protocol and strict argument/path validation for single-instance Otter CLI.
use serde::Serialize;
use serde_json::Value;

pub const MAX_CLI_IPC_BYTES: usize = 16 * 1024;
pub const EXIT_OK: i32 = 0;
pub const EXIT_ERROR: i32 = 1;
pub const EXIT_INVALID_ARGS: i32 = 2;
pub const EXIT_NO_INSTANCE: i32 = 3;
pub const E_PRIVACY_POLICY_BLOCKED: i32 = 4;
pub const MAX_HISTORY_LIMIT: usize = 100;
pub const DEFAULT_HISTORY_LIMIT: usize = 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CaptureMode {
    Region,
    Window,
    Screen,
    Last,
}

crate::impl_json_enum! {
    for CaptureMode {
        "region" => Region,
        "window" => Window,
        "screen" => Screen,
        "last" => Last,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureReq {
    pub mode: CaptureMode,
    pub copy: bool,
    pub quick_access: bool,
    pub ocr: bool,
    pub redact: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out: Option<String>,
    pub json: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PinReq {
    pub image_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
    pub json: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrReq {
    pub image_path: String,
    pub json: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryReq {
    pub search: String,
    pub limit: usize,
    pub json: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "cmd", rename_all = "kebab-case")]
pub enum CliRequest {
    Capture(CaptureReq),
    Pin(PinReq),
    Ocr(OcrReq),
    History(HistoryReq),
}

impl CliRequest {
    pub fn wants_json(&self) -> bool {
        match self {
            Self::Capture(r) => r.json,
            Self::Pin(r) => r.json,
            Self::Ocr(r) => r.json,
            Self::History(r) => r.json,
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        match self {
            Self::Capture(r) => {
                if let Some(out) = &r.out {
                    validate_local_abs_path(out)?;
                }
                Ok(())
            }
            Self::Pin(r) => {
                validate_local_abs_path(&r.image_path)?;
                if r.x.is_some() != r.y.is_some() {
                    return Err("cli_incomplete_position");
                }
                if let Some(g) = &r.group {
                    if g.trim().is_empty()
                        || g.trim() != g
                        || g.len() > 128
                        || g.chars().any(char::is_control)
                    {
                        return Err("cli_invalid_group_name");
                    }
                }
                Ok(())
            }
            Self::Ocr(r) => validate_local_abs_path(&r.image_path),
            Self::History(r) => {
                if r.search.trim().is_empty()
                    || r.search.len() > 512
                    || r.search.chars().any(char::is_control)
                {
                    return Err("cli_invalid_search_query");
                }
                if r.limit == 0 || r.limit > MAX_HISTORY_LIMIT {
                    return Err("cli_invalid_history_limit");
                }
                Ok(())
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliResponse {
    pub ok: bool,
    pub exit_code: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl CliResponse {
    pub fn ok_data(data: Value) -> Self {
        Self {
            ok: true,
            exit_code: EXIT_OK,
            error_code: None,
            message: None,
            data: Some(data),
        }
    }

    pub fn ok_message(message: impl Into<String>, data: Option<Value>) -> Self {
        Self {
            ok: true,
            exit_code: EXIT_OK,
            error_code: None,
            message: Some(message.into()),
            data,
        }
    }

    pub fn err(exit_code: i32, error_code: &str, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            exit_code,
            error_code: Some(error_code.to_owned()),
            message: Some(message.into()),
            data: None,
        }
    }

    pub fn privacy_blocked(message: impl Into<String>) -> Self {
        Self::err(
            E_PRIVACY_POLICY_BLOCKED,
            "E_PRIVACY_POLICY_BLOCKED",
            message,
        )
    }
}

#[path = "cli_protocol_path.rs"]
mod path;
pub use path::validate_local_abs_path;
#[path = "cli_protocol_wire.rs"]
mod wire;
pub use wire::{decode_request, decode_response, encode_frame};
#[path = "cli_protocol_args.rs"]
mod args;
pub use args::parse_cli_args;

#[cfg(test)]
#[path = "cli_protocol_tests.rs"]
mod tests;
