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
#[path = "record_hint_consent.rs"]
mod consent;
#[path = "record_export_dialog.rs"]
mod export_dialog;
#[path = "presentation_input_hud.rs"]
mod hints;
#[path = "record_hud_window.rs"]
mod hud;
#[path = "record_preview.rs"]
mod preview;
pub(super) const COMMAND: usize = 0x230b;
const HUD_REFRESH_MS: u32 = 100;
#[derive(Default)]
struct Controls {
    direct_mp4: AtomicBool,
    burn: consent::Consent,
    proof: hints::Proof,
    edges: std::sync::Mutex<Vec<(u64, Edge)>>,
    audio: std::sync::Mutex<otter_runtime::record_session::audio::Source>,
    pause: source_lifetime::Phase,
    finish: AtomicBool,
    elapsed: AtomicU64,
    staged: AtomicU64,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Pause,
    Resume,
    Stop,
}
impl Controls {
    fn edge(&self, edge: Edge) -> Result<()> {
        use otter_runtime::record_session::audio;
        if *self
            .audio
            .lock()
            .map_err(|_| fail("audio control unavailable"))?
            != audio::Source::Silent
        {
            let mut q = self
                .edges
                .lock()
                .map_err(|_| fail("record control unavailable"))?;
            if q.len() >= 32 {
                return Err(fail("record control queue full"));
            }
            q.push((audio::now().map_err(fail)?, edge));
        }
        Ok(())
    }
}
use otter_runtime::{
    capture_wgc::recording as window_capture, live_window_target::Target as WindowTarget,
};
#[path = "record_worker.rs"]
mod recording_worker;
#[path = "record_source_lifetime.rs"]
mod source_lifetime;
use recording_worker::worker;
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
            crate::desktop::modal_message::show(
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
    let candidates = capture_windows::candidates()?;
    let Some((rect, whole)) =
        capture_region::select_record_target(candidates.iter().map(|c| c.0).collect())?
    else {
        return Ok(());
    };
    let window = if whole {
        let &(_, raw, pid) = candidates
            .iter()
            .find(|c| {
                c.0.left <= rect.left
                    && c.0.top <= rect.top
                    && c.0.right >= rect.right
                    && c.0.bottom >= rect.bottom
            })
            .ok_or_else(|| Error::from(E_ABORT))?;
        let hwnd = HWND(raw as *mut _);
        if hwnd == GetShellWindow() || hwnd == GetDesktopWindow() {
            return Err(Error::from(E_ACCESSDENIED));
        }
        let target = WindowTarget::bind(hwnd)?;
        if target.process_id() != pid || window_capture::bounds(&target).map_err(fail)? != rect {
            return Err(Error::from(E_ABORT));
        }
        Some(target)
    } else {
        None
    };
    let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONULL);
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(monitor, &mut info).ok()?;
    let Some((movie, recorded_rect)) = hud::show(owner, rect, info.rcWork, window)? else {
        return Ok(());
    };
    if !IsWindow(Some(owner)).as_bool() {
        return Ok(());
    }
    let (movie, choice) = if movie.direct_mp4() {
        (movie, codec::Choice::full(codec::Format::Mp4))
    } else {
        let Some((movie, preview)) =
            super::capture::stage_video_near(owner, Some(recorded_rect), move |stop| {
                preview::prepare(movie, stop).map_err(|e| e.to_string())
            })
            .map_err(fail)?
        else {
            return Ok(());
        };
        if !IsWindow(Some(owner)).as_bool() {
            return Ok(());
        }
        let Some(choice) = export_dialog::choose(owner, preview, Some(recorded_rect))? else {
            return Ok(());
        };
        (movie, choice)
    };
    let Some(path) =
        super::session_asset_dialog::choose_path(owner, ui_text::text("record-folder"))?
    else {
        return Ok(());
    };
    let dirs = crate::install_file_leases::directories(&path, |_, _| Ok(())).map_err(fail)?;
    let out = super::capture::stage_video_near(owner, Some(recorded_rect), move |cancel| {
        super::export_image_autosave::archive_file::Staged::prepare_recording(
            dirs.last().expect("leased directory"),
            movie,
            choice,
            cancel,
        )
        // Keep the whole consented directory chain pinned through UI-side publication.
        .map(|stage| (stage, dirs))
        .map_err(|e| e.to_string())
    })
    .map_err(fail)?;
    if let Some((prepared, _dirs)) = out.filter(|_| IsWindow(Some(owner)).as_bool()) {
        prepared.commit_recording().map_err(fail)?;
    }
    Ok(())
}
