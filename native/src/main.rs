//! Standalone native entry using an isolated OtterNative profile; --settings takes priority, without automatic mainline-directory access.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
mod startup_session;
#[cfg(windows)]
mod startup_settings;
#[cfg(windows)]
#[cold]
#[inline(never)]
fn invalid_arg(message: &dyn std::fmt::Display) -> windows::core::Error {
    windows::core::Error::new(
        windows::Win32::Foundation::E_INVALIDARG,
        message.to_string(),
    )
}

#[cfg(windows)]
#[cold]
#[inline(never)]
fn fail_error(message: &dyn std::fmt::Display) -> windows::core::Error {
    windows::core::Error::new(windows::Win32::Foundation::E_FAIL, message.to_string())
}

#[cfg(windows)]
#[cold]
#[inline(never)]
fn run_inherited_worker<E: std::fmt::Display>(
    run: fn() -> Result<(), E>,
) -> windows::core::Result<()> {
    run().map_err(|e| fail_error(&e))
}

#[cfg(windows)]
#[cold]
#[inline(never)]
fn run_restart_checkpoint(args: &[std::ffi::OsString]) -> windows::core::Result<()> {
    let (Some(revision), Some(digest), None) = (
        args.get(1).and_then(|v| v.to_str()),
        args.get(2).and_then(|v| v.to_str()),
        args.get(3),
    ) else {
        return Err(invalid_arg(
            &"Expected --check-restart-checkpoint REVISION SHA256",
        ));
    };
    otter_native::desktop::Startup::default().check_restart_checkpoint(revision, digest)?;
    println!("native-restart-checkpoint: revision={revision} restored=true read-only=true");
    Ok(())
}

#[cfg(windows)]
#[cold]
#[inline(never)]
fn run_tile_entry(command: otter_native::tile_cli::Command) -> windows::core::Result<()> {
    if !otter_native::elevation_status::allows_desktop_integrations() {
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_ACCESSDENIED,
            "Run Tile in a standard Otter session",
        ));
    }
    // Output enumeration prints JSON and exits; resident Tile still requires a watchdog.
    let _emergency = (command != otter_native::tile_cli::Command::Outputs)
        .then(otter_native::emergency_watchdog::install);
    otter_native::desktop::tile_terminal::run(command)
}

#[cfg(windows)]
#[inline(never)]
fn try_dispatch_special_cli(args: &[std::ffi::OsString]) -> Option<windows::core::Result<()>> {
    if matches!(
        args.first().and_then(|a| a.to_str()),
        Some("capture" | "pin" | "ocr" | "history")
    ) {
        let json = args.iter().any(|a| a == "--json");
        let parsed = args
            .iter()
            .map(|a| a.to_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .and_then(|values| otter_core::cli_protocol::parse_cli_args(&values))
            .unwrap_or_else(|| Err("Invalid CLI argument encoding".into()));
        otter_native::cli_client::run(parsed, json);
    }
    // Windows chooses the desktop token. Private compute entries enforce their
    // own ordinary-token and job limits before reading inherited input.
    if args
        .first()
        .is_some_and(|a| a == "--check-restart-checkpoint")
    {
        return Some(run_restart_checkpoint(args));
    }
    if args.len() == 1 && args[0] == "--check-login-startup" {
        return Some(
            otter_native::autostart::query()
                .map_err(|e| fail_error(&e))
                .map(|normal| {
                    println!("native-login-startup: ordinary={normal:?} read-only=true");
                }),
        );
    }
    // Retired ANGLE children must not enter private workers or read settings/inherited handles.
    if args.iter().any(|arg| arg == "--native-shader-worker") {
        return Some(Err(invalid_arg(&"Legacy ANGLE worker is retired")));
    }
    macro_rules! worker_entry {
        ($parse:expr, $run:expr) => {
            match $parse(args) {
                Ok(true) => return Some(run_inherited_worker($run)),
                Ok(false) => {}
                Err(e) => return Some(Err(invalid_arg(&e))),
            }
        };
    }
    worker_entry!(
        otter_native::live_browser_scroll::process::parse,
        otter_native::live_browser_scroll::process::run_inherited
    );
    if args
        .iter()
        .any(|a| a == otter_native::capture_uia_probe::FLAG)
    {
        if args.len() != 1 {
            return Some(Err(windows::core::Error::from(
                windows::Win32::Foundation::E_INVALIDARG,
            )));
        }
        return Some(run_inherited_worker(
            otter_native::capture_uia_probe::run_inherited,
        ));
    }
    if args
        .iter()
        .any(|a| a == otter_native::capture_uia_probe::SOP_FLAG)
    {
        if args.len() != 1 {
            return Some(Err(windows::core::Error::from(
                windows::Win32::Foundation::E_INVALIDARG,
            )));
        }
        return Some(run_inherited_worker(
            otter_native::capture_uia_probe::run_sop_inherited,
        ));
    }
    worker_entry!(
        otter_native::live_source_uia::process::parse,
        otter_native::live_source_uia::process::run_inherited
    );
    worker_entry!(
        otter_native::surface_javascript_worker::parse,
        otter_native::surface_javascript_worker::run_inherited
    );
    worker_entry!(
        otter_native::shader_hlsl::process::parse,
        otter_native::shader_hlsl::process::run_inherited
    );
    worker_entry!(
        otter_native::shader_hlsl::session::parse,
        otter_native::shader_hlsl::session::run_inherited
    );
    worker_entry!(
        otter_native::surface_webp_worker::parse,
        otter_native::surface_webp_worker::run_inherited
    );
    worker_entry!(
        otter_native::surface_webp_worker::parse_session,
        otter_native::surface_webp_worker::run_session_inherited
    );
    worker_entry!(
        otter_native::surface_svg_worker::parse,
        otter_native::surface_svg_worker::run_inherited
    );
    worker_entry!(
        otter_native::surface_svg_worker::parse_session,
        otter_native::surface_svg_worker::run_session_inherited
    );
    // Route recovery children before settings/session/desktop initialization; they cannot access user profiles.
    match otter_native::live_recovery_runtime::parse(args) {
        Ok(Some(parent)) => {
            return Some(
                otter_native::live_recovery_runtime::run_inherited(parent)
                    .map_err(|e| fail_error(&e)),
            );
        }
        Ok(None) => {}
        Err(e) => return Some(Err(invalid_arg(&e))),
    }
    match otter_native::emergency_watchdog::parse(args) {
        Ok(Some(parent)) => {
            return Some(
                otter_native::emergency_watchdog::run_inherited(parent).map_err(|e| fail_error(&e)),
            );
        }
        Ok(None) => {}
        Err(e) => return Some(Err(invalid_arg(&e))),
    }
    match otter_native::tile_cli::parse(args) {
        Ok(Some(command)) => return Some(run_tile_entry(command)),
        Ok(None) => {}
        Err(msg) => return Some(Err(invalid_arg(&msg))),
    }
    None
}

#[cfg(windows)]
enum HostAction {
    WorkspaceCheck,
    Session(startup_session::Session),
    Capture {
        pinned: bool,
        region: bool,
    },
    Run {
        image: Option<std::path::PathBuf>,
        smoke: bool,
        pinned: bool,
    },
}

#[cfg(windows)]
fn absolute_arg(path: std::path::PathBuf) -> windows::core::Result<std::path::PathBuf> {
    std::path::absolute(path).map_err(|e| invalid_arg(&e))
}

#[cfg(windows)]
#[inline(never)]
fn parse_host_cli(
    args: Vec<std::ffi::OsString>,
) -> windows::core::Result<(
    startup_settings::Options,
    Option<std::path::PathBuf>,
    HostAction,
)> {
    let (args, options) = startup_settings::extract(args).map_err(|m| invalid_arg(&m))?;
    let settings = options.settings.clone().map(absolute_arg).transpose()?;
    if options.workspace_check {
        if args.len() != 1 {
            return Err(invalid_arg(
                &"--workspace-check cannot be combined with workspace inputs",
            ));
        }
        return Ok((options, settings, HostAction::WorkspaceCheck));
    }
    if let Some(mut session) = startup_session::parse(&args).map_err(|m| invalid_arg(&m))? {
        session.path = absolute_arg(session.path)?;
        session.assets = session.assets.map(absolute_arg).transpose()?;
        return Ok((options, settings, HostAction::Session(session)));
    }
    let mut image = None;
    let mut smoke = false;
    let mut pinned = false;
    let mut capture = false;
    let mut region = false;
    for argument in args {
        if argument == "--smoke-test" {
            smoke = true;
        } else if argument == "--pin" {
            pinned = true;
        } else if argument == "--capture" {
            capture = true;
        } else if argument == "--capture-region" {
            capture = true;
            region = true;
        } else if image.is_none() && !argument.to_string_lossy().starts_with('-') {
            image = Some(std::path::PathBuf::from(argument));
        } else {
            return Err(invalid_arg(
                &"Usage: otter-native [image-path] [--pin] [--smoke-test] [--settings path] | otter-native (--capture | --capture-region) [--pin] [--settings path]",
            ));
        }
    }
    if capture && (image.is_some() || smoke) {
        return Err(invalid_arg(
            &"--capture cannot be combined with image-path or --smoke-test",
        ));
    }
    if capture {
        return Ok((options, settings, HostAction::Capture { pinned, region }));
    }
    if pinned && image.is_none() {
        return Err(invalid_arg(&"--pin requires an image path"));
    }
    Ok((
        options,
        settings,
        HostAction::Run {
            image,
            smoke,
            pinned,
        },
    ))
}

#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !args.is_empty() {
        if let Some(result) = try_dispatch_special_cli(&args) {
            return result;
        }
    }
    let _emergency = otter_native::emergency_watchdog::install();
    let (options, settings, action) = parse_host_cli(args)?;
    // Candidate directories must already be absolute local paths; never first absolutize/canonicalize relative/device paths.
    let startup = otter_native::desktop::Startup {
        settings: settings.as_deref(),
        shader_candidate: options.candidate.as_deref(),
        shader_smoke_peer: options.peer.as_deref(),
    };
    match action {
        HostAction::WorkspaceCheck => startup.check_workspace(),
        HostAction::Session(s) => startup.run_session(s.path, s.assets, s.space, s.check),
        HostAction::Capture { pinned, region } => startup.run_capture(pinned, region),
        HostAction::Run {
            image,
            smoke,
            pinned,
        } => startup.run(image.as_deref(), smoke, pinned),
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Otter native requires Windows");
    std::process::exit(1);
}
