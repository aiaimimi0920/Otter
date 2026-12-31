//! Independent Tile management/output paths reuse device-pairing/authorization owners; ordinary screenshot workspaces do not initialize them.
use super::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    device_authorization_config::{Action, Config},
    device_authorization_owner::{Event, Owner},
    device_authorization_runtime::Task,
    tile_cli::Command,
    tile_runtime::{now_ms, Runtime},
};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use windows::core::{Error, Result};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
#[path = "tile_terminal_chrome.rs"]
mod chrome;
#[path = "tile_manager.rs"]
mod manager;
#[path = "tile_output_owner.rs"]
mod output;
#[path = "tile_output_status.rs"]
mod status;
fn fail(message: impl Into<String>) -> Error {
    Error::new(E_FAIL, message.into())
}
pub(super) fn config(origin: &str, profile: Option<&Path>) -> Result<Config> {
    Config::from_lookup(origin, |key| {
        if key == "OTTER_NATIVE_PROFILE_DIR" {
            profile
                .map(|p| p.as_os_str().to_owned())
                .or_else(|| std::env::var_os(key))
        } else {
            std::env::var_os(key)
        }
    })
    .map_err(|e| fail(format!("Tile configuration: {e:?}")))
}
pub fn run(command: Command) -> Result<()> {
    if command == Command::Outputs {
        let outputs = crate::tile_outputs::enumerate().map_err(fail)?;
        println!(
            "{}",
            otter_core::json_utf8::to_string(&outputs).map_err(|_| fail("Tile output JSON"))?
        );
        return Ok(());
    }
    let Command::Run {
        output,
        origin,
        profile,
    } = command
    else {
        unreachable!()
    };
    // Neither the manager nor its output child initializes a workspace.
    super::settings_startup::resolve_in_profile(None, false, profile.as_deref())?
        .install_startup_ui()?;
    let name = format!(
        "Local\\Otter.Native.Tile.{}",
        output.as_deref().unwrap_or("control")
    );
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let handle = unsafe { CreateMutexW(None, false, windows::core::PCWSTR(wide.as_ptr()))? };
    struct Guard(HANDLE);
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    let _guard = Guard(handle);
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Err(fail("Tile output already running"));
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }
    let _com = Com;
    let prior = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if prior.0.is_null() {
        return Err(Error::from_win32());
    }
    struct Dpi(DPI_AWARENESS_CONTEXT);
    impl Drop for Dpi {
        fn drop(&mut self) {
            unsafe {
                let _ = SetThreadDpiAwarenessContext(self.0);
            }
        }
    }
    let _dpi = Dpi(prior);
    match output {
        Some(id) => output_run(&id, &origin, profile.as_deref()),
        None => manager::run(&origin, profile.as_deref()),
    }
}
fn authorize(origin: &str, profile: Option<&Path>) -> Result<Owner> {
    let mut owner = Owner::new();
    owner
        .start(Task::Configured {
            config: config(origin, profile)?,
            action: Action::Renew,
        })
        .map_err(|e| fail(format!("Tile authorization: {e:?}")))?;
    loop {
        pump()?;
        for event in owner.poll() {
            match event {
                Event::Authorized { .. } => return Ok(owner),
                Event::Failed { .. } => {
                    return Err(fail(
                        "Tile device authorization failed; pair/approve in Tile manager first",
                    ))
                }
                _ => {}
            }
        }
        wait(50);
    }
}
fn output_run(id: &str, origin: &str, profile: Option<&Path>) -> Result<()> {
    let mut owner = authorize(origin, profile)?;
    let status = status::StatusWindow::new()?;
    let mut output = output::Output::new(id);
    output.observe(crate::tile_outputs::enumerate());
    let mut probe = Instant::now();
    let mut error = None;
    let mut running = false;
    loop {
        if let Err(e) = pump() {
            error = Some(e);
            break;
        }
        if status.stopped() {
            output.stop();
        }
        // Performance audit optimization (Tier 3.7):
        // Active Tile windows already react immediately to `WM_DISPLAYCHANGE | WM_DPICHANGED`; relax synchronous
        // `EnumDisplayDevicesW` probing from 500ms to 5s while `Running` to avoid 1.5–10ms display-driver stalls,
        // and wait on `output.wake_handle()` so published frames present immediately instead of sleeping up to 100ms.
        let probe_interval = if running {
            Duration::from_secs(5)
        } else {
            Duration::from_millis(500)
        };
        if probe.elapsed() >= probe_interval {
            output.observe(crate::tile_outputs::enumerate());
            probe = Instant::now();
        }
        match output.tick(&mut owner, origin, profile) {
            Ok(output::Status::Running) => {
                running = true;
                status.hide();
            }
            Ok(output::Status::Waiting) => {
                running = false;
                status.show(crate::ui_text::text("integration-tile-wait-display"))
            }
            Ok(output::Status::Draining) => {
                running = false;
                status.show(crate::ui_text::text("integration-tile-draining"))
            }
            Ok(output::Status::Stopped) => break,
            Err(e) => {
                error = Some(e);
                break;
            }
        }
        wait_handle(output.wake_handle(), 100);
    }
    output.stop();
    while !output.drain() {
        if let Err(e) = pump() {
            if error.is_none() {
                error = Some(e);
            }
        }
        wait(25);
    }
    owner.close();
    error.map_or(Ok(()), Err)
}
pub(super) fn pump() -> Result<()> {
    unsafe {
        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                return Err(fail("Tile stopped"));
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}
pub(super) fn wait(ms: u32) {
    wait_handle(None, ms);
}
fn wait_handle(handle: Option<HANDLE>, ms: u32) {
    unsafe {
        let handles = handle.map(|h| [h]);
        let _ = MsgWaitForMultipleObjectsEx(
            handles.as_ref().map(|h| h.as_slice()),
            ms,
            QS_ALLINPUT,
            MWMO_INPUTAVAILABLE,
        );
    }
}
