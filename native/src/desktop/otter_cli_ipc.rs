//! One local, same-token pipe. Block on kernel events while idle, with bounded frames and UI handoffs.
#[path = "otter_cli_identity.rs"]
mod identity;
use super::otter_cli_dispatch::{self as dispatch, Action, Answer};
use crate::win_prelude::foundation::*;
use identity::current_identity;
pub(crate) use identity::verify_server;
use otter_core::cli_protocol::{
    decode_request, encode_frame, CliResponse, EXIT_INVALID_ARGS, MAX_CLI_IPC_BYTES,
};
use otter_media::live_recovery_pipe::Pipe;
use std::{
    io::{self, Read, Write},
    os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows::core::HSTRING;
use windows::Win32::Foundation::{
    LocalFree, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HLOCAL, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
const IO_TIMEOUT: Duration = Duration::from_secs(3);
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
pub(crate) fn default_pipe_name() -> Result<String, String> {
    let (user, _, session) = current_identity()?;
    Ok(format!(r"\\.\pipe\Otter.Cli.v1.{user}.{session}"))
}
fn build_restricted_sddl(user: &str, level: &str) -> String {
    format!("D:P(A;;GA;;;{user})S:(ML;;NW;;;{level})")
}
pub(super) struct PendingRequest {
    pub action: Action,
    pub reply: mpsc::SyncSender<Answer>,
    pub deadline: Instant,
    connected: Arc<AtomicBool>,
}
pub(super) struct Server {
    stop: Arc<AtomicBool>,
    event: Arc<OwnedHandle>,
    rx: Arc<Mutex<mpsc::Receiver<PendingRequest>>>,
    thread: Option<JoinHandle<()>>,
}
impl Server {
    pub(super) fn start(wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, String> {
        Self::start_at(default_pipe_name()?, wake)
    }
    fn start_at(name: String, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, String> {
        let id = current_identity()?;
        let sddl = build_restricted_sddl(&id.0, &id.1);
        let mut pipe = create_pipe(&name, &sddl).map_err(|e| e.to_string())?;
        let event = Arc::new(event_handle()?);
        let connect = event_handle()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel(1);
        let rx = Arc::new(Mutex::new(rx));
        let pending = rx.clone();
        let stopped = stop.clone();
        let done = event.clone();
        let thread = std::thread::Builder::new()
            .name("otter-cli-ipc".into())
            .spawn(move || {
                let raw = HANDLE(pipe.handle().as_raw_handle());
                while !stopped.load(Ordering::Acquire) {
                    if !accept(raw, &connect, &done) {
                        break;
                    }
                    let _ = serve(&mut pipe, &id, &done, |req| {
                        let deadline = Instant::now() + REQUEST_TIMEOUT;
                        let alive = || {
                            !stopped.load(Ordering::Acquire)
                                && Instant::now() < deadline
                                && unsafe { PeekNamedPipe(raw, None, 0, None, None, None) }.is_ok()
                        };
                        dispatch::worker(req, &stopped, |action| {
                            if !alive() {
                                return Err(timeout());
                            }
                            let connected = Arc::new(AtomicBool::new(true));
                            let (reply, answer) = mpsc::sync_channel(1);
                            tx.try_send(PendingRequest {
                                action,
                                reply,
                                deadline,
                                connected: connected.clone(),
                            })
                            .map_err(|_| timeout())?;
                            wake();
                            // Poll only while a command is in flight; shutdown must not join a worker blocked on the UI.
                            loop {
                                if !alive() {
                                    connected.store(false, Ordering::Release);
                                    // The pipe has a single producer. No later command can
                                    // have entered this slot before serve() returns.
                                    let _ = pending
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .try_recv();
                                    return Err(timeout());
                                }
                                match answer.recv_timeout(Duration::from_millis(100)) {
                                    Ok(response) => return Ok(response),
                                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                                        return Err(timeout())
                                    }
                                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                                }
                            }
                        })
                    });
                    unsafe {
                        let _ = DisconnectNamedPipe(raw);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            stop,
            event,
            rx,
            thread: Some(thread),
        })
    }
    pub(super) fn try_recv(&self) -> Option<PendingRequest> {
        self.rx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .try_iter()
            .find(|p| p.connected.load(Ordering::Acquire))
    }
    pub(super) fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        unsafe {
            let _ = SetEvent(HANDLE(self.event.as_raw_handle()));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown();
    }
}
fn timeout() -> CliResponse {
    CliResponse::err(1, "E_TIMEOUT", "Otter is busy, shutting down or timed out")
}
fn event_handle() -> Result<OwnedHandle, String> {
    unsafe {
        CreateEventW(None, true, false, None)
            .map(|h| OwnedHandle::from_raw_handle(h.0))
            .map_err(|e| e.to_string())
    }
}
fn create_pipe(name: &str, sddl: &str) -> windows::core::Result<Pipe> {
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &HSTRING::from(sddl),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let size = (MAX_CLI_IPC_BYTES + 4) as u32;
        let h = CreateNamedPipeW(
            &HSTRING::from(name),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            size,
            size,
            3000,
            Some(&sa),
        );
        let result = if h.is_invalid() {
            Err(windows::core::Error::from_win32())
        } else {
            Ok(Pipe::from_overlapped(OwnedHandle::from_raw_handle(h.0)))
        };
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        result
    }
}
fn accept(pipe: HANDLE, event: &OwnedHandle, stop: &OwnedHandle) -> bool {
    unsafe {
        let mut ov = OVERLAPPED {
            hEvent: HANDLE(event.as_raw_handle()),
            ..Default::default()
        };
        match ConnectNamedPipe(pipe, Some(&mut ov)) {
            Ok(()) => true,
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => true,
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                let ready = WaitForMultipleObjects(
                    &[ov.hEvent, HANDLE(stop.as_raw_handle())],
                    false,
                    u32::MAX,
                ) == WAIT_OBJECT_0;
                if !ready {
                    let _ = CancelIoEx(pipe, Some(&ov));
                }
                // The kernel may still own `ov` even after cancellation was requested.
                let finished = GetOverlappedResult(pipe, &ov, &mut 0, true).is_ok();
                ready && finished
            }
            Err(e) if e.code() == ERROR_NO_DATA.to_hresult() => true,
            Err(_) => false,
        }
    }
}
fn serve(
    pipe: &mut Pipe,
    id: &identity::Identity,
    stop: &OwnedHandle,
    run: impl FnOnce(otter_core::cli_protocol::CliRequest) -> CliResponse,
) -> io::Result<()> {
    let raw = HANDLE(pipe.handle().as_raw_handle());
    let mut input = pipe.io(Some(Instant::now() + IO_TIMEOUT), Some(stop.as_handle()));
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    let mut body = vec![0; if len <= MAX_CLI_IPC_BYTES { len } else { 0 }];
    input.read_exact(&mut body)?;
    unsafe { identity::verify_client(raw, id) }.map_err(io::Error::other)?;
    let response = if body.is_empty() {
        CliResponse::err(
            EXIT_INVALID_ARGS,
            "E_FRAME_TOO_LARGE",
            "Invalid IPC frame length",
        )
    } else {
        match decode_request(&body) {
            Ok(req) => run(req),
            Err(code) => CliResponse::err(EXIT_INVALID_ARGS, code, "Invalid CLI request"),
        }
    };
    let frame = encode_frame(&response)
        .or_else(|_| {
            encode_frame(&CliResponse::err(
                1,
                "E_RESPONSE_TOO_LARGE",
                "Response exceeds 16 KiB",
            ))
        })
        .map_err(io::Error::other)?;
    let mut output = pipe.io(Some(Instant::now() + IO_TIMEOUT), Some(stop.as_handle()));
    output.write_all(&frame)?;
    // Wait for the client to close after reading. Never use an unbounded FlushFileBuffers.
    // An oversized sender may still be writing its body. Drain without
    // allocating from the untrusted length or extending the I/O deadline.
    let mut scratch = [0; 4096];
    let mut remaining = if len > MAX_CLI_IPC_BYTES {
        len.min(4 * MAX_CLI_IPC_BYTES)
    } else {
        0
    };
    while remaining > 0 {
        let n = remaining.min(scratch.len());
        match output.read(&mut scratch[..n]) {
            Ok(0) | Err(_) => return Ok(()),
            Ok(n) => remaining -= n,
        }
    }
    let _ = output.read(&mut [0]);
    Ok(())
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "otter_cli_ipc_tests.rs"]
mod tests;
