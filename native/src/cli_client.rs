//! No new console or second profile owner: all four public commands require a resident Otter.
use crate::desktop::otter_cli_ipc;
use otter_core::cli_protocol::{
    decode_response, encode_frame, CliRequest, CliResponse, EXIT_ERROR, EXIT_INVALID_ARGS,
    EXIT_NO_INSTANCE, EXIT_OK, MAX_CLI_IPC_BYTES,
};
use otter_media::live_recovery_pipe::Pipe;
use std::{
    io::{Read, Write},
    os::windows::io::{FromRawHandle, OwnedHandle},
    time::{Duration, Instant},
};
use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetFileType, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    FILE_SHARE_NONE, FILE_TYPE_DISK, FILE_TYPE_PIPE, OPEN_EXISTING, SECURITY_IDENTIFICATION,
    SECURITY_SQOS_PRESENT,
};
use windows::Win32::System::Pipes::WaitNamedPipeW;
#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(dw_process_id: u32) -> i32;
}
fn attach_parent_console() {
    // AttachConsole may replace inherited output handles. Keep redirected stdout/stderr intact.
    use std::os::windows::io::AsRawHandle;
    let redirected = |handle| {
        matches!(
            unsafe { GetFileType(HANDLE(handle)) },
            FILE_TYPE_PIPE | FILE_TYPE_DISK
        )
    };
    if !redirected(std::io::stdout().as_raw_handle())
        && !redirected(std::io::stderr().as_raw_handle())
    {
        unsafe {
            let _ = AttachConsole(u32::MAX);
        }
    }
}
pub(crate) fn send_to_pipe(name: &str, req: &CliRequest) -> Result<CliResponse, PipeError> {
    let frame = encode_frame(req).map_err(|e| PipeError::Protocol(e.into()))?;
    send_raw_to_pipe(name, &frame)
}
#[derive(Debug)]
pub(crate) enum PipeError {
    NotFound,
    Protocol(String),
    Io(String),
}
impl From<std::io::Error> for PipeError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}
pub(crate) fn send_raw_to_pipe(name: &str, frame: &[u8]) -> Result<CliResponse, PipeError> {
    let name = HSTRING::from(name);
    let until = Instant::now() + Duration::from_secs(2);
    let handle = loop {
        match unsafe {
            CreateFileW(
                &name,
                (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        } {
            Ok(h) => break h,
            Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => {
                return Err(PipeError::NotFound)
            }
            Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() => {
                let remaining = until.saturating_duration_since(Instant::now()).as_millis() as u32;
                if remaining == 0 || !unsafe { WaitNamedPipeW(&name, remaining) }.as_bool() {
                    return Err(PipeError::Io("Resident Otter is busy".into()));
                }
            }
            Err(e) => return Err(PipeError::Io(e.to_string())),
        }
    };
    let owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    unsafe { otter_cli_ipc::verify_server(handle) }.map_err(|e| PipeError::Io(e.to_string()))?;
    let mut pipe = unsafe { Pipe::from_overlapped(owned) };
    pipe.io(Some(Instant::now() + Duration::from_secs(3)), None)
        .write_all(frame)?;
    let mut input = pipe.io(
        Some(Instant::now() + otter_cli_ipc::REQUEST_TIMEOUT + Duration::from_secs(6)),
        None,
    );
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if !(1..=MAX_CLI_IPC_BYTES).contains(&len) {
        return Err(PipeError::Protocol("Invalid response length".into()));
    }
    let mut body = vec![0; len];
    input.read_exact(&mut body)?;
    decode_response(&body).map_err(|e| PipeError::Protocol(e.into()))
}
fn emit(resp: &CliResponse, want_json: bool) {
    use otter_core::native_ocr_codes::inert_text;
    if want_json {
        if let Ok(line) = serde_json::to_string(resp) {
            let _ = writeln!(std::io::stdout(), "{}", inert_text(&line));
        }
    } else if resp.ok {
        if let Some(msg) = &resp.message {
            let _ = writeln!(std::io::stdout(), "{}", inert_text(msg));
        } else if let Some(data) = &resp.data {
            if let Some(text) = data.get("fullText").and_then(|v| v.as_str()) {
                let _ = writeln!(std::io::stdout(), "{}", inert_text(text));
            } else if let Ok(pretty) = serde_json::to_string_pretty(data) {
                let _ = writeln!(std::io::stdout(), "{}", inert_text(&pretty));
            }
        }
    } else {
        let code = resp.error_code.as_deref().unwrap_or("E_ERROR");
        let msg = resp.message.as_deref().unwrap_or("Failed");
        let _ = writeln!(
            std::io::stderr(),
            "{}: {}",
            inert_text(code),
            inert_text(msg)
        );
    }
}

/// Entry point called from `main.rs` for the 4 public subcommands. Exits with normative exit code.
pub fn run(parsed: Result<CliRequest, String>, json: bool) -> ! {
    attach_parent_console();
    let req = match parsed {
        Ok(r) => r,
        Err(msg) => {
            emit(
                &CliResponse::err(EXIT_INVALID_ARGS, "E_INVALID_ARGS", msg),
                json,
            );
            std::process::exit(EXIT_INVALID_ARGS);
        }
    };
    let want_json = req.wants_json();
    let resp = match crate::desktop::otter_cli_ipc::default_pipe_name() {
        Ok(pipe) => match send_to_pipe(&pipe, &req) {
            Ok(r) => r,
            Err(PipeError::NotFound) => CliResponse::err(
                EXIT_NO_INSTANCE,
                "E_NO_INSTANCE",
                "Otter resident instance is not running",
            ),
            Err(PipeError::Protocol(e) | PipeError::Io(e)) => {
                CliResponse::err(EXIT_ERROR, "E_IPC_FAILED", e)
            }
        },
        Err(e) => CliResponse::err(EXIT_ERROR, "E_IDENTITY_FAILED", e),
    };
    let code = if resp.ok { EXIT_OK } else { resp.exit_code };
    emit(&resp, want_json);
    std::process::exit(code);
}
