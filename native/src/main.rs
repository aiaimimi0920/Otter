//! Standalone native entry using an isolated OtterNative profile; --settings takes priority, without automatic mainline-directory access.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
mod startup_session;
#[cfg(windows)]
mod startup_settings;
#[cfg(windows)]
fn main() -> windows::core::Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    // Windows chooses the desktop token. Private compute entries enforce their
    // own ordinary-token and job limits before reading inherited input.
    if args
        .first()
        .is_some_and(|a| a == "--check-restart-checkpoint")
    {
        let (Some(revision), Some(digest), None) = (
            args.get(1).and_then(|v| v.to_str()),
            args.get(2).and_then(|v| v.to_str()),
            args.get(3),
        ) else {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_INVALIDARG,
                "Expected --check-restart-checkpoint REVISION SHA256",
            ));
        };
        otter_native::desktop::Startup::default().check_restart_checkpoint(revision, digest)?;
        println!("native-restart-checkpoint: revision={revision} restored=true read-only=true");
        return Ok(());
    }
    if args.len() == 1 && args[0] == "--check-login-startup" {
        let normal = otter_native::autostart::query().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        })?;
        println!("native-login-startup: ordinary={normal:?} read-only=true");
        return Ok(());
    }
    // Retired ANGLE children must not enter private workers or read settings/inherited handles.
    if args.iter().any(|arg| arg == "--native-shader-worker") {
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_INVALIDARG,
            "Legacy ANGLE worker is retired",
        ));
    }
    if otter_native::live_browser_scroll::process::parse(&args).map_err(|e| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, e.to_string())
    })? {
        return otter_native::live_browser_scroll::process::run_inherited().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        });
    }
    if args
        .iter()
        .any(|a| a == otter_native::capture_uia_probe::FLAG)
    {
        if args.len() != 1 {
            return Err(windows::core::Error::from(
                windows::Win32::Foundation::E_INVALIDARG,
            ));
        }
        return otter_native::capture_uia_probe::run_inherited().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        });
    }
    if otter_native::live_source_uia::process::parse(&args).map_err(|e| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, e.to_string())
    })? {
        return otter_native::live_source_uia::process::run_inherited().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        });
    }
    if otter_native::surface_javascript_worker::parse(&args).map_err(|e| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, e.to_string())
    })? {
        return otter_native::surface_javascript_worker::run_inherited().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        });
    }
    if otter_native::shader_hlsl::process::parse(&args).map_err(|e| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, e.to_string())
    })? {
        return otter_native::shader_hlsl::process::run_inherited().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        });
    }
    if otter_native::shader_hlsl::session::parse(&args).map_err(|e| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, e.to_string())
    })? {
        return otter_native::shader_hlsl::session::run_inherited().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        });
    }
    if otter_native::surface_webp_worker::parse(&args).map_err(|e| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, e.to_string())
    })? {
        return otter_native::surface_webp_worker::run_inherited().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        });
    }
    if otter_native::surface_webp_worker::parse_session(&args).map_err(|e| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, e.to_string())
    })? {
        return otter_native::surface_webp_worker::run_session_inherited().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        });
    }
    if otter_native::surface_svg_worker::parse(&args).map_err(|e| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, e.to_string())
    })? {
        return otter_native::surface_svg_worker::run_inherited().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        });
    }
    if otter_native::surface_svg_worker::parse_session(&args).map_err(|e| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, e.to_string())
    })? {
        return otter_native::surface_svg_worker::run_session_inherited().map_err(|e| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, e.to_string())
        });
    }
    // Route recovery children before settings/session/desktop initialization; they cannot access user profiles.
    if let Some(parent) = otter_native::live_recovery_runtime::parse(&args).map_err(|error| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, error.to_string())
    })? {
        return otter_native::live_recovery_runtime::run_inherited(parent).map_err(|error| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, error.to_string())
        });
    }
    if let Some(parent) = otter_native::emergency_watchdog::parse(&args).map_err(|error| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, error.to_string())
    })? {
        return otter_native::emergency_watchdog::run_inherited(parent).map_err(|error| {
            windows::core::Error::new(windows::Win32::Foundation::E_FAIL, error.to_string())
        });
    }
    if let Some(command) = otter_native::tile_cli::parse(&args).map_err(|message| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, message)
    })? {
        if !otter_native::elevation_status::allows_desktop_integrations() {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_ACCESSDENIED,
                "Run Tile in a standard Otter session",
            ));
        }
        // Output enumeration prints JSON and exits; resident Tile still requires a watchdog.
        let _emergency = (command != otter_native::tile_cli::Command::Outputs)
            .then(otter_native::emergency_watchdog::install);
        return otter_native::desktop::tile_terminal::run(command);
    }
    let _emergency = otter_native::emergency_watchdog::install();
    let (args, options) = startup_settings::extract(args).map_err(|message| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, message)
    })?;
    let settings = options
        .settings
        .map(std::path::absolute)
        .transpose()
        .map_err(|error| {
            windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, error.to_string())
        })?;
    // Candidate directories must already be absolute local paths; never first absolutize/canonicalize relative/device paths.
    let startup = otter_native::desktop::Startup {
        settings: settings.as_deref(),
        shader_candidate: options.candidate.as_deref(),
        shader_smoke_peer: options.peer.as_deref(),
    };
    if options.workspace_check {
        if args.len() != 1 {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_INVALIDARG,
                "--workspace-check cannot be combined with workspace inputs",
            ));
        }
        return startup.check_workspace();
    }
    if let Some(session) = startup_session::parse(&args).map_err(|message| {
        windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, message)
    })? {
        let absolute = |path: std::path::PathBuf| {
            std::path::absolute(path).map_err(|error| {
                windows::core::Error::new(
                    windows::Win32::Foundation::E_INVALIDARG,
                    error.to_string(),
                )
            })
        };
        return startup.run_session(
            absolute(session.path)?,
            session.assets.map(absolute).transpose()?,
            session.space,
            session.check,
        );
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
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_INVALIDARG,
                "Usage: otter-native [image-path] [--pin] [--smoke-test] [--settings path] | otter-native (--capture | --capture-region) [--pin] [--settings path]",
            ));
        }
    }
    if capture && (image.is_some() || smoke) {
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_INVALIDARG,
            "--capture cannot be combined with image-path or --smoke-test",
        ));
    }
    if capture {
        return startup.run_capture(pinned, region);
    }
    if pinned && image.is_none() {
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_INVALIDARG,
            "--pin requires an image path",
        ));
    }
    startup.run(image.as_deref(), smoke, pinned)
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Otter native requires Windows");
    std::process::exit(1);
}
