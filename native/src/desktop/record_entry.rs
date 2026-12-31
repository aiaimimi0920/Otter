//! Explicit local recording action. The picker grants a rectangle, never
//! clipboard/input authority. Display affinity and placement precede readback.
use super::{
    capture_input, capture_region, capture_windows, desktop_icons::TempHideGuard, file_dialog,
    foundation::*, State,
};
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{capture_job::CaptureJob, ui_text};
use otter_runtime::{
    capture_target::Target,
    capture_wgc::recording as window_capture,
    live_window_target::Target as WindowTarget,
    record_session::{
        audio::{AudioSources, LiveMix, Source},
        Recording, Session,
    },
};
use std::{
    io,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use windows::core::{w, Error, Result, HSTRING};

#[path = "record_appearance.rs"]
pub(super) mod appearance;
#[path = "record_burnin_hook.rs"]
mod burnin_hook;
#[path = "record_export_codec.rs"]
pub(super) mod codec;
#[path = "record_hint_consent.rs"]
mod consent;
#[path = "record_direct_toast.rs"]
mod direct_toast;
#[path = "record_export_dialog.rs"]
mod export_dialog;
pub(super) use export_dialog::studio::Studio;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "record_export_ux_tests.rs"]
mod export_ux_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "record_follow_webcam_tests.rs"]
mod follow_webcam_tests;
#[path = "presentation_input_hud.rs"]
mod hints;
#[path = "record_hud_window.rs"]
mod hud;
#[path = "record_preview.rs"]
mod preview;
#[path = "record_worker.rs"]
mod recording_worker;
#[path = "record_export_render.rs"]
mod render;
#[path = "record_source_lifetime.rs"]
mod source_lifetime;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "record_ux_tests.rs"]
mod ux_tests;
#[path = "record_webcam_playback.rs"]
mod webcam_playback;

use recording_worker::worker;

pub(super) const COMMAND: usize = 0x230b;
const HUD_REFRESH_MS: u32 = 100;

#[derive(Default)]
struct Controls {
    direct_mp4: AtomicBool,
    auto_zoom_enabled: AtomicBool,
    smooth_cursor: AtomicBool,
    burn: consent::Consent,
    proof: hints::Proof,
    edges: Mutex<Vec<(u64, Edge)>>,
    audio: Mutex<Source>,
    audio_sources: Mutex<AudioSources>,
    live_mix: LiveMix,
    burnin: Arc<burnin_hook::BurninBus>,
    dpi_scale_x100: AtomicU32,
    pause: source_lifetime::Phase,
    finish: AtomicBool,
    elapsed: AtomicU64,
    staged: AtomicU64,
    follow_enabled: AtomicBool,
    follow_locked: AtomicBool,
    live_origin: AtomicU64,
    webcam_frame: Arc<otter_media::record_webcam_convert::LatestWebcamFrame>,
    pip_style: Mutex<otter_core::record_webcam_pip::PipStyle>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Pause,
    Resume,
    Stop,
}

impl Controls {
    fn effective_audio_sources(&self) -> AudioSources {
        if let Ok(src) = self.audio_sources.lock() {
            if src.any() {
                return *src;
            }
        }
        self.audio
            .lock()
            .map(|s| AudioSources::from_source(*s))
            .unwrap_or_default()
    }

    fn dpi_scale(&self) -> f32 {
        let v = self.dpi_scale_x100.load(Ordering::Acquire);
        if v == 0 {
            1.0
        } else {
            (v as f32 / 100.0).clamp(0.5, 4.0)
        }
    }

    fn edge(&self, edge: Edge) -> Result<()> {
        if self.effective_audio_sources().any() {
            let mut q = self
                .edges
                .lock()
                .map_err(|_| fail("record control unavailable"))?;
            if q.len() >= 32 {
                return Err(fail("record control queue full"));
            }
            q.push((
                otter_runtime::record_session::audio::now().map_err(fail)?,
                edge,
            ));
        }
        Ok(())
    }
}

fn fail(e: impl ToString) -> Error {
    Error::new(E_FAIL, e.to_string())
}

pub(super) unsafe fn start(owner: HWND, state: &State) {
    with_recording(state, |icons| {
        if let Err(error) = run(state, icons) {
            report_error(owner, error);
        }
    });
}

unsafe fn with_recording(state: &State, record: impl FnOnce(TempHideGuard)) {
    if !capture_input::exclusive_available(state)
        || !super::tool_panel_availability::Availability::capture(state)
            .is_some_and(|a| a.allows(COMMAND))
        || state.record_studio.activate()
    {
        return;
    }
    let Some(_capture) = file_dialog::Guard::begin(&state.capture_active) else {
        return;
    };
    let Some(_dialog) = file_dialog::Guard::begin(&state.file_dialog) else {
        return;
    };
    let _qa_suspend = super::quick_access_dock::CaptureSuspendGuard::enter();
    let icons = TempHideGuard::enter(state.interaction_extras.get().hide_desktop_icons);
    super::capture_countdown::cancel();
    record(icons);
}

unsafe fn report_error(owner: HWND, e: Error) {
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

unsafe fn run(state: &State, icons: TempHideGuard) -> Result<()> {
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
    let strip = hud::prepare(rect, info.rcWork, window, state.auto_zoom_prefs.get());
    state.record_studio.recorder.open(state, strip, icons)
}

unsafe fn finish_recording(
    owner: HWND,
    state: &State,
    movie: Recording,
    recorded_rect: RECT,
    initial_zoom: bool,
    az_enabled: bool,
) -> Result<()> {
    if az_enabled != initial_zoom {
        let mut next = state.auto_zoom_prefs.get();
        next.enabled = az_enabled;
        state.auto_zoom_prefs.set(next);
        state.wave3_prefs_update_requested.set(true);
    }
    if !IsWindow(Some(owner)).as_bool() {
        return Ok(());
    }
    if movie.direct_mp4() {
        if let Some(saved) =
            export_dialog::deliver::publish_direct_mp4(owner, recorded_rect, movie)?
        {
            let _ = direct_toast::show(owner, saved, recorded_rect);
        }
        return Ok(());
    }
    let Some((movie, preview)) =
        super::capture::stage_video_near(owner, Some(recorded_rect), true, move |stop| {
            preview::prepare(movie, stop).map_err(|e| e.to_string())
        })
        .map_err(fail)?
    else {
        return Ok(());
    };
    if !IsWindow(Some(owner)).as_bool() {
        return Ok(());
    }
    state
        .record_studio
        .open(state, movie, preview, recorded_rect)
}

unsafe fn publish(
    owner: HWND,
    recorded_rect: RECT,
    movie: Recording,
    delivery: export_dialog::deliver::Delivery,
) -> Result<()> {
    if let Some(folder) = delivery.folder {
        if let Some(saved) = export_dialog::deliver::publish_to_chosen_folder(
            owner,
            Some(recorded_rect),
            movie,
            delivery.choice,
            &delivery.stem,
            folder,
        )? {
            let _ = direct_toast::show(owner, saved, recorded_rect);
        }
    } else if let Some(saved) = export_dialog::deliver::publish_to_default_saved(
        owner,
        Some(recorded_rect),
        movie,
        delivery.choice,
        Some(&delivery.stem),
    )? {
        let _ = export_dialog::deliver::copy_published_to_clipboard(owner, &saved);
        let _ = direct_toast::show(owner, saved, recorded_rect);
    }
    Ok(())
}
