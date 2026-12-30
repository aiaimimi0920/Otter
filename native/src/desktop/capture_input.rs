//! Explicit capture entry points; ordinary region captures preserve pins, specialized captures temporarily hide hosts, and both reuse background-load commits.
use super::{image::Image, State};
use windows::{
    core::{w, Error, Result, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Dwm::DwmFlush,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};
pub(super) const COMMAND: usize = 0x1044;
pub(super) const FULL_SCREEN: usize = 0x1045;
pub(super) const NEW_PIN: usize = 0x104d;
pub(super) const NEW_FULL_PIN: usize = 0x104f;
pub(super) const LONG_VERTICAL: usize = 0x1066;
pub(super) const LONG_HORIZONTAL: usize = 0x1067;
pub(super) const LONG_RECORDING: usize = 0x10BE;
pub(super) const SILENT_OCR: usize = 0x10BF;
pub(super) const QUICK_SAVE: usize = 0x231F;
pub(super) const FROZEN: usize = 0x2370;
pub(super) const QUICK_ACCESS: usize = 0x2371;
pub(super) const TUTORIAL: usize = 0x2372;
pub(super) fn is_silent(command: usize) -> bool {
    matches!(command, SILENT_OCR | QUICK_SAVE)
}
#[path = "capture_input_dynamic.rs"]
pub(super) mod dynamic;
#[path = "long_capture_finish_route.rs"]
pub(super) mod finish_route;
#[path = "capture_live_input.rs"]
pub(super) mod live;
#[path = "long_capture_dialog.rs"]
pub(super) mod long_capture_dialog;
pub(super) use long_capture_dialog::preview as thumbnail_display;
#[path = "capture_route.rs"]
mod route;
use dynamic::Delivery;
use otter_core::capture_commit_intent::Intent;
pub(super) use route::report_start_failure;
#[path = "capture_info.rs"]
pub(super) mod info;
// Common capture entry points preserve current edits; replacement remains only in explicitly named menu commands.
pub(super) const DEFAULT: usize = NEW_PIN;
pub(super) fn exclusive_available(state: &State) -> bool {
    !state.capture_active.get() && !state.file_dialog.get() && !state.modals.blocked()
}
pub(super) fn hotkey_available(state: &State) -> bool {
    !state.capture_active.get()
        && (!state.file_dialog.get() || state.modals.is_popup_flag(&state.file_dialog))
        && !state.modals.blocked_excluding_popup()
}
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
#[path = "capture_input_smoke.rs"]
mod smoke;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
pub(super) use smoke::run as smoke;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
pub(super) use smoke::shared as smoke_shared;
struct Hidden(Vec<(HWND, bool, isize)>);
impl Hidden {
    unsafe fn for_state(hwnd: HWND, state: &State) -> Self {
        // Release the shared-list borrow after snapshotting; ShowWindow/selection messages may reenter the host.
        let mut windows = state.capture_windows.borrow().clone();
        for own in [hwnd, state.tool_panel.get(), state.parameters_ui.window()] {
            if !windows.contains(&own) {
                windows.push(own);
            }
        }
        Self::new(&windows)
    }
    unsafe fn new(windows: &[HWND]) -> Self {
        let saved = windows
            .iter()
            .filter(|window| IsWindow(Some(**window)).as_bool())
            .map(|window| {
                (
                    *window,
                    IsWindowVisible(*window).as_bool(),
                    GetWindowLongPtrW(*window, GWLP_USERDATA),
                )
            })
            .collect::<Vec<_>>();
        let guard = Self(saved);
        for (window, visible, _) in &guard.0 {
            if *visible {
                let _ = ShowWindow(*window, SW_HIDE);
            }
        }
        guard
    }
}
impl Drop for Hidden {
    fn drop(&mut self) {
        unsafe {
            for (window, visible, identity) in &self.0 {
                if *visible
                    && IsWindow(Some(*window)).as_bool()
                    && GetWindowLongPtrW(*window, GWLP_USERDATA) == *identity
                {
                    let _ = ShowWindow(*window, SW_SHOWNOACTIVATE);
                }
            }
        }
    }
}
/// Hide our own pins only for the fresh sample. Do not write history or
/// archive the sample, and restore visibility on every early return.
pub(super) unsafe fn without_hosts<T>(
    hwnd: HWND,
    state: &State,
    sample: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let _capture = super::file_dialog::Guard::begin(&state.capture_active)
        .ok_or_else(|| Error::from(E_ABORT))?;
    let _dialog =
        super::file_dialog::Guard::begin(&state.file_dialog).ok_or_else(|| Error::from(E_ABORT))?;
    let _pause = state.long_recorder.pause();
    let _qa_suspend = super::quick_access_dock::CaptureSuspendGuard::enter();
    let hidden = Hidden::for_state(hwnd, state);
    if hidden
        .0
        .iter()
        .any(|(window, _, _)| IsWindowVisible(*window).as_bool())
    {
        return Err(Error::from(E_ABORT));
    }
    DwmFlush()?;
    sample()
}
pub(super) unsafe fn start(hwnd: HWND, state: &State, command: usize) {
    start_inner(hwnd, state, command, false);
}
pub(super) unsafe fn start_from_hotkey(hwnd: HWND, state: &State, command: usize) {
    start_inner(hwnd, state, command, true);
}
unsafe fn start_inner(hwnd: HWND, state: &State, command: usize, allow_popup: bool) {
    match command {
        c if c == super::whiteboard_overlay::COMMAND => {
            return super::whiteboard_overlay::start(hwnd, state)
        }
        c if c == super::record_entry::COMMAND => return super::record_entry::start(hwnd, state),
        TUTORIAL => return super::sop_capture_session::start(hwnd, state),
        _ => {}
    }
    let Some(route) = route::Route::resolve(command) else {
        return;
    };
    if state.long_recorder.occupied()
        && matches!(command, LONG_RECORDING | LONG_VERTICAL | LONG_HORIZONTAL)
    {
        return;
    }
    let available = if allow_popup {
        hotkey_available(state)
    } else {
        exclusive_available(state)
    };
    if !available {
        return;
    }
    let availability = if allow_popup {
        super::tool_panel_availability::Availability::hotkey_capture(state)
    } else {
        super::tool_panel_availability::Availability::capture(state)
    };
    if !availability.is_some_and(|value| value.allows(command)) {
        return;
    }
    let Some(_capture) = super::file_dialog::Guard::begin(&state.capture_active) else {
        return;
    };
    let _dialog = if allow_popup && state.modals.is_popup_flag(&state.file_dialog) {
        None
    } else {
        let Some(guard) = super::file_dialog::Guard::begin(&state.file_dialog) else {
            return;
        };
        Some(guard)
    };
    let _suspend_popup = allow_popup.then(|| state.modals.suspend_popup());
    let _pause = state.long_recorder.pause();
    if !route.quick_region && !route.new_pin && !super::open_image::confirm_replace(hwnd, state) {
        return;
    }
    super::capture_countdown::cancel();
    if is_silent(command) {
        super::silent_capture_job::supersede();
    }
    let hide_icons = state.interaction_extras.get().hide_desktop_icons;
    let intent = std::cell::Cell::new(route.preset_intent);
    let result = run_delivery(hwnd, state, route.new_pin, |owner| {
        let _qa_suspend = super::quick_access_dock::CaptureSuspendGuard::enter();
        // Scope temporary desktop-icon hiding strictly to selection & pixel acquisition so icons
        // restore immediately before the new pin window opens and begins interactive dragging.
        let _icons = super::desktop_icons::TempHideGuard::enter(hide_icons);
        // Freeze before enumerating windows or changing the visible desktop. The
        // SDR crop must never be resampled through the ordinary HDR release path.
        if command == FROZEN {
            return route::freeze(
                super::capture::virtual_desktop,
                super::capture_windows::snapshot,
                super::capture_region::select_positioned,
            )
            .map(|sel| {
                sel.map(|(img, org)| super::quick_access_actions::frozen_delivery(state, img, org))
            });
        }
        // Ordinary region captures preserve the current desktop; specialized Live/scrolling captures retain their own visibility policies.
        if route.quick_region {
            let regions = state.capture_history.borrow().recent_regions_snapshot();
            return dynamic::acquire_with(
                route.new_pin,
                || {
                    let selected = super::capture_region::select_with_intent(
                        regions,
                        None,
                        super::quick_access_actions::capture_preset(state, route.preset_intent),
                    )?;
                    if let Some(selected) = &selected {
                        intent.set(Some(selected.intent));
                    }
                    Ok(selected)
                },
                owner,
                || super::open_image::confirm_replace(hwnd, state),
                |selected| {
                    if !is_silent(command)
                        && matches!(selected.intent, Intent::SilentOcr | Intent::QuickSave)
                    {
                        super::silent_capture_job::supersede();
                    }
                    dynamic::prepare(hwnd, state, selected)
                },
            );
        }
        let _hidden = Hidden::for_state(hwnd, state);
        DwmFlush()?;
        if command == LONG_RECORDING {
            let windows = super::capture_windows::snapshot()?;
            let frame = super::capture::virtual_desktop()?;
            let Some(rect) =
                super::capture_region::select_recording(frame.image, frame.origin, windows)?
            else {
                return Ok(None);
            };
            state.long_recorder.start(state, rect, _hidden, _icons)?;
            return Ok(None);
        }
        let acquired = route.acquire_with(
            super::capture_windows::snapshot,
            super::capture::virtual_desktop,
            super::capture_region::select_adjustable,
        )?;
        if matches!(command, LONG_VERTICAL | LONG_HORIZONTAL) {
            if let Some((image, Some(origin))) = acquired {
                let source_size = (image.width, image.height);
                let axis = if command == LONG_VERTICAL {
                    crate::long_capture::Axis::Vertical
                } else {
                    crate::long_capture::Axis::Horizontal
                };
                return long_capture_dialog::show(hwnd, image, origin, axis, state).map(|result| {
                    result.map(|image| Delivery::Long(image, origin, axis, source_size))
                });
            }
            Ok(None)
        } else {
            Ok(acquired.map(|(image, origin)| Delivery::Image(image, origin)))
        }
    });
    if command == LONG_RECORDING {
        if let Err(error) = result {
            report_start_failure(hwnd, state, "long-capture-start-failed", &error);
        }
    } else {
        report_failure(hwnd, intent.get(), result);
    }
}
pub(super) unsafe fn recapture(hwnd: HWND, state: &State, last: crate::capture_last_region::Last) {
    if !exclusive_available(state) {
        return;
    }
    let Some(_capture) = super::file_dialog::Guard::begin(&state.capture_active) else {
        return;
    };
    let Some(_dialog) = super::file_dialog::Guard::begin(&state.file_dialog) else {
        return;
    };
    let _pause = state.long_recorder.pause();
    super::capture_countdown::cancel();
    let hide_icons = state.interaction_extras.get().hide_desktop_icons;
    let regions = state.capture_history.borrow().recent_regions_snapshot();
    let intent = std::cell::Cell::new(None);
    let result = run_delivery(hwnd, state, true, |owner| {
        let _qa_suspend = super::quick_access_dock::CaptureSuspendGuard::enter();
        let _icons = super::desktop_icons::TempHideGuard::enter(hide_icons);
        dynamic::acquire_with(
            true,
            || {
                let preset = super::quick_access_actions::capture_preset(state, None);
                let s = super::capture_region::select_with_intent(regions, Some(last), preset)?;
                intent.set(s.as_ref().map(|selection| selection.intent));
                Ok(s)
            },
            owner,
            || true,
            |selected| {
                if matches!(selected.intent, Intent::SilentOcr | Intent::QuickSave) {
                    super::silent_capture_job::supersede();
                }
                dynamic::prepare(hwnd, state, selected)
            },
        )
    });
    report_failure(hwnd, intent.get(), result);
}
use route::report_failure;
#[cfg(any(test, debug_assertions, feature = "smoke-test"))]
unsafe fn run_with(
    hwnd: HWND,
    state: &State,
    capture: impl FnOnce() -> Result<Option<Image>>,
) -> Result<()> {
    run_destination(hwnd, state, false, capture)
}
pub(super) unsafe fn select_delay_region(_hwnd: HWND, state: &State) -> Result<Option<RECT>> {
    if !super::capture_countdown::ready(state) || !exclusive_available(state) {
        return Ok(None);
    }
    let Some(_capture) = super::file_dialog::Guard::begin(&state.capture_active) else {
        return Ok(None);
    };
    let Some(_dialog) = super::file_dialog::Guard::begin(&state.file_dialog) else {
        return Ok(None);
    };
    let _pause = state.long_recorder.pause();
    state.canvas.borrow_mut().cancel_gesture();
    if !GetCapture().is_invalid() {
        let _ = ReleaseCapture();
    }
    let last = state.capture_history.borrow().last_region.clone();
    let _qa_suspend = super::quick_access_dock::CaptureSuspendGuard::enter();
    super::capture_region::select_delayed(super::capture_windows::snapshot()?, last)
}

pub(super) unsafe fn delayed(hwnd: HWND, state: &State, region: RECT) -> Result<()> {
    if !super::capture_countdown::ready(state) || !exclusive_available(state) {
        return Ok(());
    }
    let Some(_capture) = super::file_dialog::Guard::begin(&state.capture_active) else {
        return Ok(());
    };
    let Some(_dialog) = super::file_dialog::Guard::begin(&state.file_dialog) else {
        return Ok(());
    };
    let _pause = state.long_recorder.pause();
    run_delivery(hwnd, state, true, |_| {
        let _qa_suspend = super::quick_access_dock::CaptureSuspendGuard::enter();
        let width = region.right.saturating_sub(region.left);
        let height = region.bottom.saturating_sub(region.top);
        let image = super::capture::region(region.left, region.top, width, height)?;
        Ok(Some(Delivery::Delayed(
            image,
            POINT {
                x: region.left,
                y: region.top,
            },
        )))
    })
}
pub(super) unsafe fn run_destination(
    hwnd: HWND,
    state: &State,
    new_pin: bool,
    capture: impl FnOnce() -> Result<Option<Image>>,
) -> Result<()> {
    run_positioned(hwnd, state, new_pin, || {
        capture().map(|result| result.map(|image| (image, None)))
    })
}
pub(super) unsafe fn run_positioned(
    hwnd: HWND,
    state: &State,
    new_pin: bool,
    capture: impl FnOnce() -> Result<Option<(Image, Option<POINT>)>>,
) -> Result<()> {
    run_delivery(hwnd, state, new_pin, |_| {
        capture().map(|result| result.map(|(image, origin)| Delivery::Image(image, origin)))
    })
}
unsafe fn run_delivery(
    hwnd: HWND,
    state: &State,
    new_pin: bool,
    capture: impl FnOnce(&dyn Fn() -> Result<bool>) -> Result<Option<Delivery>>,
) -> Result<()> {
    state.canvas.borrow_mut().cancel_gesture();
    if !GetCapture().is_invalid() {
        let _ = ReleaseCapture();
    }
    let stamp = state.canvas.borrow().editor.document_stamp();
    let owner = || {
        if !IsWindow(Some(hwnd)).as_bool() {
            return Ok(false);
        }
        if !stamp.matches(&state.canvas.borrow().editor) {
            return Err(Error::new(E_ABORT, "Document changed during capture"));
        }
        Ok(true)
    };
    let image = {
        let _scope = super::export_image_autosave::Selector::enter(&state.image_archive);
        capture(&owner)?
    };
    let Some(delivery) = image else {
        return Ok(());
    };
    if !owner()? {
        return Ok(());
    }
    match delivery {
        Delivery::Delayed(image, origin) => {
            let last = super::capture_monitors::remember(origin, image.width, image.height);
            super::open_job::start_ordinary_sdr(hwnd, state, image, origin, last)
        }
        Delivery::Long(image, origin, axis, source_size) => {
            super::open_job::start_long(hwnd, state, image, origin, axis, source_size)
        }
        Delivery::Image(image, origin) => {
            if new_pin {
                super::open_job::start_pin(hwnd, state, image, origin)
            } else {
                super::open_job::start_image(hwnd, state, image, origin)
            }
        }
        Delivery::Copy(image, origin) => {
            let rect = RECT {
                left: 0,
                top: 0,
                right: image.width as i32,
                bottom: image.height as i32,
            };
            super::clipboard::copy_region(hwnd, &image, rect, origin, Some(&state.image_archive))
        }
        Delivery::Export(image) => super::export_job::capture_dialog(hwnd, state, image),
        Delivery::SilentOcr(image, origin) => {
            super::silent_ocr_job::start(hwnd, state, image, origin);
            Ok(())
        }
        Delivery::QuickSave(image, origin) => {
            super::silent_quick_save::start(hwnd, state, image, origin);
            Ok(())
        }
        Delivery::QuickAccess {
            image,
            origin,
            remember_rect,
            meta,
        } => super::quick_access_dock::enqueue(hwnd, state, image, origin, remember_rect, meta),
        Delivery::Prepared {
            prepared,
            origin,
            meta,
            edit,
            remember_rect,
        } => {
            super::open_job::start_capture_destination(hwnd, state, new_pin || edit, || {
                let captured = super::smoke_timing::run("capture-commit", || {
                    prepared.commit(&std::sync::atomic::AtomicBool::new(false), || {
                        IsWindow(Some(hwnd)).as_bool()
                            && stamp.matches(&state.canvas.borrow().editor)
                    })
                })
                .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
                // Remember the selection, not its optional decorative shadow.
                let last = remember_rect.and_then(|rect| {
                    super::capture_monitors::remember(
                        POINT {
                            x: rect.left,
                            y: rect.top,
                        },
                        rect.right.abs_diff(rect.left),
                        rect.bottom.abs_diff(rect.top),
                    )
                });
                Ok(super::open_job::Input::Ordinary(
                    captured, origin, last, meta,
                ))
            })?;
            if edit {
                if let Some(pin) = state
                    .new_pin
                    .borrow_mut()
                    .as_mut()
                    .and_then(|pins| pins.first_mut())
                {
                    pin.edit_on_open = true;
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "capture_input_tests.rs"]
mod visibility_tests;
