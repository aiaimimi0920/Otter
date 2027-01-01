//! Explicit local recording action. The picker grants a rectangle, never
//! clipboard/input authority. Display affinity and placement precede readback.
use super::{
    capture_input, capture_region, capture_windows, desktop_icons::TempHideGuard, file_dialog,
    foundation::*, State,
};
use crate::ui_text;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use otter_runtime::{
    capture_wgc::recording as window_capture, live_window_target::Target as WindowTarget,
    record_session::Recording,
};
use std::sync::atomic::Ordering;
use windows::core::{w, Error, Result, HSTRING};

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
use otter_record_ui::record_entry::{codec, hints};
pub(super) use otter_record_ui::record_entry::{
    direct_toast, export_dialog, fail, hud, preview, COMMAND,
};

#[path = "record_hud_session.rs"]
mod hud_session;
#[path = "record_export_studio.rs"]
mod studio_host;
pub(super) use studio_host::Studio;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "record_export_studio_tests.rs"]
mod studio_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "record_toast_dock_tests.rs"]
mod toast_dock_tests;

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
