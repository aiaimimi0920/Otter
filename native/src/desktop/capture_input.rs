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
#[path = "capture_input_dynamic.rs"]
mod dynamic;
#[path = "long_capture_finish_route.rs"]
pub(super) mod finish_route;
#[path = "capture_live_input.rs"]
pub(super) mod live;
#[path = "long_capture_dialog.rs"]
mod long_capture_dialog;
pub(super) use long_capture_dialog::preview as thumbnail_display;
#[path = "capture_route.rs"]
mod route;
use dynamic::Delivery;
use otter_core::capture_commit_intent::Intent;
#[path = "capture_info.rs"]
pub(super) mod info;
// Common capture entry points preserve current edits; replacement remains only in explicitly named menu commands.
pub(super) const DEFAULT: usize = NEW_PIN;
pub(super) fn exclusive_available(state: &State) -> bool {
    !state.capture_active.get() && !state.file_dialog.get() && !state.modals.blocked()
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
pub(super) unsafe fn start(hwnd: HWND, state: &State, command: usize) {
    if command == super::whiteboard_overlay::COMMAND {
        super::whiteboard_overlay::start(hwnd, state);
        return;
    }
    if command == super::record_entry::COMMAND {
        super::record_entry::start(hwnd, state);
        return;
    }
    let Some(route) = route::Route::resolve(command) else {
        return;
    };
    if !exclusive_available(state) {
        return;
    }
    if !super::tool_panel_availability::Availability::capture(state)
        .is_some_and(|value| value.allows(command))
    {
        return;
    }
    let Some(_capture) = super::file_dialog::Guard::begin(&state.capture_active) else {
        return;
    };
    let Some(_dialog) = super::file_dialog::Guard::begin(&state.file_dialog) else {
        return;
    };
    if !route.new_pin && !super::open_image::confirm_replace(hwnd, state) {
        return;
    }
    super::capture_countdown::cancel();
    let result = run_delivery(hwnd, state, route.new_pin, || {
        // Ordinary region captures preserve the current desktop; specialized Live/scrolling captures retain their own visibility policies.
        let _hidden = (!route.quick_region).then(|| Hidden::for_state(hwnd, state));
        DwmFlush()?;
        if route.quick_region {
            let last = state.capture_history.borrow().last_region.clone();
            let Some((screen, intent)) =
                super::capture_region::select_with_intent(last, super::capture_region::docked())?
            else {
                return Ok(None);
            };
            return Ok(
                dynamic::prepare(hwnd, state, screen)?.map(|delivery| match delivery {
                    Delivery::Prepared(p, o, m) if intent != Intent::Pin => {
                        Delivery::Action(p, o, intent, m)
                    }
                    other => other,
                }),
            );
        }
        if command == LONG_RECORDING {
            let windows = super::capture_windows::snapshot()?;
            let frame = super::capture::virtual_desktop()?;
            let Some(rect) =
                super::capture_region::select_recording(frame.image, frame.origin, windows)?
            else {
                return Ok(None);
            };
            return long_capture_dialog::show_recording(hwnd, rect, &state.capture_active)
                .map(|result| result.map(Delivery::Recording));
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
                return long_capture_dialog::show(hwnd, image, origin, axis, &state.capture_active)
                    .map(|result| {
                        result.map(|image| Delivery::Long(image, origin, axis, source_size))
                    });
            }
            Ok(None)
        } else {
            Ok(acquired.map(|(image, origin)| Delivery::Image(image, origin)))
        }
    });
    if let Err(error) = result {
        if IsWindow(Some(hwnd)).as_bool() {
            MessageBoxW(
                Some(hwnd),
                &HSTRING::from(crate::ui_text::format(
                    "capture-failed",
                    &[("error", error.to_string().into())],
                )),
                w!("Otter"),
                MB_OK | MB_ICONWARNING,
            );
        }
    }
}
unsafe fn run_with(
    hwnd: HWND,
    state: &State,
    capture: impl FnOnce() -> Result<Option<Image>>,
) -> Result<()> {
    run_destination(hwnd, state, false, capture)
}
pub(super) unsafe fn select_delay_region(hwnd: HWND, state: &State) -> Result<Option<RECT>> {
    if !super::capture_countdown::ready(state) || !exclusive_available(state) {
        return Ok(None);
    }
    let Some(_capture) = super::file_dialog::Guard::begin(&state.capture_active) else {
        return Ok(None);
    };
    let Some(_dialog) = super::file_dialog::Guard::begin(&state.file_dialog) else {
        return Ok(None);
    };
    state.canvas.borrow_mut().cancel_gesture();
    if GetCapture() == hwnd {
        ReleaseCapture()?;
    }
    DwmFlush()?;
    let last = state.capture_history.borrow().last_region.clone();
    super::capture_region::select_realtime(super::capture_windows::snapshot()?, last)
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
    run_delivery(hwnd, state, true, || {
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
    run_delivery(hwnd, state, new_pin, || {
        capture().map(|result| result.map(|(image, origin)| Delivery::Image(image, origin)))
    })
}
unsafe fn run_delivery(
    hwnd: HWND,
    state: &State,
    new_pin: bool,
    capture: impl FnOnce() -> Result<Option<Delivery>>,
) -> Result<()> {
    state.canvas.borrow_mut().cancel_gesture();
    if GetCapture() == hwnd {
        ReleaseCapture()?;
    }
    let stamp = state.canvas.borrow().editor.document_stamp();
    let image = {
        let _scope = super::export_image_autosave::Selector::enter(&state.image_archive);
        capture()?
    };
    let Some(delivery) = image else {
        return Ok(());
    };
    if !IsWindow(Some(hwnd)).as_bool() {
        return Ok(());
    }
    if !stamp.matches(&state.canvas.borrow().editor) {
        return Err(Error::new(E_ABORT, "Document changed during capture"));
    }
    match delivery {
        Delivery::Delayed(image, origin) => {
            let last = super::capture_monitors::remember(origin, image.width, image.height);
            super::open_job::start_ordinary_sdr(hwnd, state, image, origin, last)
        }
        Delivery::Recording(output) => {
            let (origin, context) = dynamic::recording_context(&output)?;
            super::open_job::start_long_context(hwnd, state, output.image, origin, context)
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
        Delivery::Action(
            prepared,
            origin,
            intent @ (Intent::CopyOnly | Intent::ExportDialog),
            _,
        ) => {
            let frame = prepared.into_preview();
            let image = Image {
                width: frame.width,
                height: frame.height,
                pixels: frame.pixels,
            };
            if intent == Intent::CopyOnly {
                let rect = RECT {
                    left: 0,
                    top: 0,
                    right: image.width as i32,
                    bottom: image.height as i32,
                };
                super::clipboard::copy_region(hwnd, &image, rect, origin)
            } else {
                super::export_job::capture_dialog(hwnd, state, image)
            }
        }
        Delivery::Prepared(..) | Delivery::Action(..) => {
            let (prepared, origin, meta, edit) = match delivery {
                Delivery::Prepared(p, o, m) => (p, o, m, false),
                Delivery::Action(p, o, _, m) => (p, o, m, true),
                _ => unreachable!(),
            };
            super::open_job::start_capture_destination(hwnd, state, new_pin || edit, || {
                let captured = super::smoke_timing::run("capture-commit", || {
                    prepared.commit(&std::sync::atomic::AtomicBool::new(false), || {
                        IsWindow(Some(hwnd)).as_bool()
                            && stamp.matches(&state.canvas.borrow().editor)
                    })
                })
                .map_err(|error| Error::new(E_FAIL, error.to_string()))?;
                let last = super::capture_monitors::remember(
                    origin,
                    captured.preview.width,
                    captured.preview.height,
                );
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
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_window_guard_preserves_hidden_state_and_tolerates_destroyed_windows() {
        unsafe {
            let window = crate::desktop::Window(
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    w!("capture guard fixture"),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap(),
            );
            let guard = Hidden::new(&[window.0, HWND::default()]);
            assert_eq!(guard.0.len(), 1);
            assert!(!IsWindowVisible(window.0).as_bool());
            drop(guard);
            assert!(!IsWindowVisible(window.0).as_bool());
            let guard = Hidden::new(&[window.0]);
            DestroyWindow(window.0).unwrap();
            drop(guard);
        }
    }
}
