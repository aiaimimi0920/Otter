//! Explicit local recording action. The picker grants a rectangle, never
//! clipboard/input authority. Display affinity and placement precede readback.
use super::{capture_input, capture_region, capture_windows, file_dialog, State};
use crate::{capture_job::CaptureJob, ui_text};
use otter_runtime::{
    capture_target::Target,
    record_session::{Recording, Session},
};
use std::{
    io,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use windows::{
    core::{w, Error, Result, HSTRING},
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*},
};
#[path = "record_export_codec.rs"]
pub(super) mod codec;
#[path = "record_export_dialog.rs"]
mod export_dialog;
#[path = "record_hud_window.rs"]
mod hud;
#[path = "record_preview.rs"]
mod preview;
pub(super) const COMMAND: usize = 0x230b;
#[derive(Default)]
struct Controls {
    pause: AtomicBool,
    finish: AtomicBool,
    elapsed: AtomicU64,
}
fn worker(rect: RECT, fps: u32, flags: Arc<Controls>) -> io::Result<CaptureJob<Recording>> {
    CaptureJob::spawn(move |cancel| {
        let target = Target::resolve(rect).map_err(|e| format!("{e:?}"))?;
        let r = target.region();
        let size = [
            r.width.try_into().map_err(|_| "width")?,
            r.height.try_into().map_err(|_| "height")?,
        ];
        let start = Instant::now();
        let clock = || start.elapsed().as_millis() as u64;
        let mut s = Session::start(
            &std::env::temp_dir(),
            size,
            fps,
            60_000,
            256 << 20,
            0,
            cancel,
        )
        .map_err(|e| e.to_string())?;
        loop {
            let now = clock();
            s = s
                .pause(now, flags.pause.load(Ordering::Acquire))
                .map_err(|e| e.to_string())?;
            if flags.finish.load(Ordering::Acquire) || s.at_limit() {
                return s.finish(now).map_err(|e| e.to_string());
            }
            s = s
                .tick(now, || {
                    let p = target
                        .capture_sdr(cancel)
                        .map_err(|e| io::Error::other(format!("{e:?}")))?;
                    if (p.width, p.height) != (r.width, r.height) {
                        return Err(io::Error::other("recording target changed"));
                    }
                    Ok(p.pixels)
                })
                .map_err(|e| e.to_string())?;
            flags.elapsed.store(s.elapsed_ms(), Ordering::Release);
            // Bound idle wakeups. Capture time counts toward the next slot.
            let interval = Duration::from_micros(1_000_000 / u64::from(fps));
            std::thread::park_timeout(
                interval.saturating_sub(Duration::from_millis(clock() - now)),
            );
        }
    })
}
fn fail(e: impl ToString) -> Error {
    Error::new(E_FAIL, e.to_string())
}
pub(super) unsafe fn start(owner: HWND, state: &State) {
    if !capture_input::exclusive_available(state)
        || !super::tool_panel_availability::Availability::capture(state)
            .is_some_and(|a| a.allows(COMMAND))
    {
        return;
    }
    let Some(_capture) = file_dialog::Guard::begin(&state.capture_active) else {
        return;
    };
    let Some(_dialog) = file_dialog::Guard::begin(&state.file_dialog) else {
        return;
    };
    super::capture_countdown::cancel();
    if let Err(e) = run(owner) {
        if IsWindow(Some(owner)).as_bool() {
            MessageBoxW(
                Some(owner),
                &HSTRING::from(ui_text::format(
                    "capture-failed",
                    &[("error", e.to_string().into())],
                )),
                w!("Otter"),
                MB_OK | MB_ICONWARNING,
            );
        }
    }
}
unsafe fn run(owner: HWND) -> Result<()> {
    let Some(rect) = capture_region::select_realtime(capture_windows::snapshot()?, None)? else {
        return Ok(());
    };
    let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONULL);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(monitor, &mut info).ok()?;
    let Some(movie) = hud::show(owner, rect, info.rcWork)? else {
        return Ok(());
    };
    if !IsWindow(Some(owner)).as_bool() {
        return Ok(());
    }
    let Some((movie, preview)) = super::capture::stage_worker(owner, move |stop| {
        preview::prepare(movie, stop).map_err(|e| e.to_string())
    })
    .map_err(fail)?
    else {
        return Ok(());
    };
    if !IsWindow(Some(owner)).as_bool() {
        return Ok(());
    }
    let Some(choice) = export_dialog::choose(owner, preview)? else {
        return Ok(());
    };
    let Some(path) =
        super::session_asset_dialog::choose_path(owner, ui_text::text("record-folder"))?
    else {
        return Ok(());
    };
    let dirs = crate::install_file_leases::directories(&path, |_, _| Ok(())).map_err(fail)?;
    let out = super::capture::stage_worker(owner, move |cancel| {
        super::export_image_autosave::archive_file::Staged::prepare_recording(
            dirs.last().expect("leased directory"),
            movie,
            choice,
            cancel,
        )
        .map_err(|e| e.to_string())
    })
    .map_err(fail)?;
    if let Some(prepared) = out.filter(|_| IsWindow(Some(owner)).as_bool()) {
        prepared.commit_recording().map_err(fail)?;
    }
    Ok(())
}
