//! Session-scoped manual scrolling-capture controls; timers only await in-flight tasks, without idle capture or input injection.
use crate::desktop::{
    foundation::*,
    image::Image,
    long_capture_source::{self, Region},
};
use crate::long_capture::{automatic, Append, Axis, Completion, MatchOptions, SessionJob};
use crate::ui_text::text as tr;
use crate::win_prelude::windowsandmessaging::*;
use std::cell::{Cell, RefCell};
use windows::core::{Error, Result, HSTRING};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "long_capture_png.rs"]
mod direct_png;
#[path = "long_capture_dialog_finish.rs"]
mod finish;
use finish::close;
#[path = "long_capture_dialog_layout.rs"]
mod layout;
#[path = "long_capture_dialog_movement.rs"]
mod movement;
#[path = "long_capture_outline.rs"]
mod outline;
#[path = "long_capture_dialog_preview.rs"]
pub(in crate::desktop) mod preview;
#[path = "long_capture_dialog_controls.rs"]
mod ui;
use ui::{
    clear_preview, controls, frame_status, procedure, request_auto, route_theme, run, status,
    waiting,
};
#[path = "long_capture_recording_overlay.rs"]
mod overlay;
#[path = "long_capture_recording.rs"]
mod recording;
#[path = "long_capture_recording_session.rs"]
mod session;
pub(in crate::desktop) use session::Recorder;
const USER: i32 = (2 * std::mem::size_of::<isize>()) as i32;
const TIMER: usize = 0x4f65;
struct Input {
    theme: neuro_mini_ui::theme::Preference,
    modeless: Cell<bool>,
    finish: finish::State,
    outline: RefCell<Option<outline::Outline>>,
    movement: movement::State,
    axis: Axis,
    forward: Cell<bool>,
    automatic: RefCell<automatic::Auto>,
    recording: recording::State,
    job: RefCell<SessionJob>,
    output: RefCell<Option<Image>>,
    preview: RefCell<Option<Image>>,
    error: RefCell<Option<String>>,
    protect: bool,
}
pub(in crate::desktop) struct Output {
    pub image: Image,
    pub axis: Option<Axis>,
    pub direction: Option<crate::long_capture::Direction>,
    pub spatial_position: Option<(i64, i64)>,
    pub frame_count: usize,
    pub source_region: Region,
}
impl Input {
    fn new(
        job: SessionJob,
        region: Region,
        axis: Axis,
        capture: &std::rc::Rc<Cell<bool>>,
        target: Option<long_capture_source::scroll::Target>,
    ) -> Self {
        Self {
            modeless: Cell::new(false),
            finish: finish::State::new(capture.clone()),
            outline: RefCell::new(None),
            movement: movement::State::new(region),
            axis,
            forward: Cell::new(true),
            automatic: RefCell::new(Default::default()),
            recording: recording::State::new(target),
            job: RefCell::new(job),
            output: RefCell::new(None),
            preview: RefCell::new(None),
            error: RefCell::new(None),
            protect: true,
            theme: neuro_mini_ui::theme::Preference::Dark,
        }
    }
}
#[cfg(test)]
pub(super) use ui::show_recording;
pub(super) unsafe fn show(
    owner: HWND,
    image: Image,
    origin: POINT,
    axis: Axis,
    state: &crate::desktop::State,
) -> Result<Option<Image>> {
    let length = match axis {
        Axis::Vertical => image.height,
        Axis::Horizontal => image.width,
    };
    let options = MatchOptions {
        minimum_overlap: (length / 4).clamp(1, 64),
        maximum_shift: length.saturating_sub(1),
        maximum_mean_error: 3.0,
    };
    let region = Region {
        left: origin.x,
        top: origin.y,
        width: image.width as i32,
        height: image.height as i32,
    };
    let job = long_capture_source::start_scrollable(region, image.pixels.clone(), axis, options)
        .or_else(|_| long_capture_source::start(region, image.pixels, axis, options))
        .map_err(|error| Error::new(E_FAIL, error))?;
    let mut input = Input::new(job, region, axis, &state.capture_active, None);
    input.theme = state.appearance.ui_theme();
    run(owner, &input)
}
unsafe fn handle(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if message == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), lp.0);
    }
    let pointer = GetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER)) as *const Input;
    let Some(input) = pointer.as_ref() else {
        return 0;
    };
    if let Some(handled) = route_theme(hwnd, message, wp, lp, input) {
        return handled;
    }
    match message {
        overlay::KEY_MESSAGE if input.modeless.get() => {
            overlay::dispatch_key(
                hwnd,
                input,
                &MSG {
                    hwnd,
                    message,
                    wParam: wp,
                    lParam: lp,
                    ..Default::default()
                },
            );
            1
        }
        WM_TIMER | WM_COMMAND if super::finish_route::suspended(hwnd) => 1,
        WM_INITDIALOG => {
            if !input.modeless.get() {
                layout::install_modal(hwnd);
            }
            if let Err(error) = input.finish.install(hwnd) {
                ui::abort_error(hwnd, input, "long-capture-route-failed", error);
                return 1;
            }
            controls(hwnd, input, false);
            if input.protect {
                if let Err(error) = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) {
                    ui::abort_error(hwnd, input, "long-capture-exclusion-failed", error);
                    return 1;
                }
                match outline::Outline::new(hwnd, input.movement.region(), true, true) {
                    Ok(outline) => *input.outline.borrow_mut() = Some(outline),
                    Err(error) => {
                        ui::abort_error(hwnd, input, "long-capture-outline-failed", error);
                        return 1;
                    }
                }
            }
            if input.recording.enabled() && !input.modeless.get() {
                recording::start(hwnd, input);
            }
            isize::from(!input.recording.enabled())
        }
        // The shaped recording window mirrors the viewport from the backing DIB
        // and owns the controls; erasing its background would flash over both.
        WM_ERASEBKGND if input.modeless.get() => {
            SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32), 1);
            1
        }
        WM_CTLCOLORBTN if input.modeless.get() => {
            crate::desktop::document_window::parameter_panel::theme::colors(message, wp, lp, false)
                .0
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED if input.recording.enabled() => {
            input.recording.stop();
            input.recording.nav.reset_panel();
            input.finish.interrupt_drain();
            let busy = input.job.borrow().is_pending();
            controls(hwnd, input, busy);
            status(hwnd, tr("long-capture-display-changed"));
            recording::drive(hwnd, input);
            1
        }
        WM_CLOSE | WM_DISPLAYCHANGE | WM_DPICHANGED => {
            if message != WM_CLOSE {
                *input.error.borrow_mut() = Some(tr("long-capture-reselect").into());
            }
            close(hwnd, input);
            1
        }
        WM_DESTROY => {
            overlay::detach_properties(hwnd);
            input.recording.cancel();
            input.finish.close();
            input.outline.borrow_mut().take();
            input.automatic.borrow_mut().stop();
            input.job.borrow_mut().cancel();
            let _ = KillTimer(Some(hwnd), TIMER);
            SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(USER), 0);
            0
        }
        super::finish_route::MESSAGE => {
            if input.finish.accepts(hwnd, wp, lp) {
                finish::request(hwnd, input);
            }
            1
        }
        recording::MESSAGE => {
            recording::notify(hwnd, input, wp);
            1
        }
        WM_COMMAND => {
            if (input.finish.pending() || input.recording.finalized())
                && !matches!(wp.0 & 0xffff, 1 | 2)
            {
                return 1;
            }
            match wp.0 & 0xffff {
                1 => finish::request(hwnd, input),
                112 => recording::command(hwnd, input),
                cmd @ 120..=125 => {
                    overlay::sidecar_ui::handle_command(hwnd, input, cmd);
                }
                command @ 108..=111 => movement::dispatch(hwnd, input, command),
                2 => close(hwnd, input),
                107 => {
                    // Disabled controls are not command-admission boundaries; reject late messages during in-flight tasks/automatic loops.
                    let allowed = {
                        let job = input.job.borrow();
                        job.can_scroll() && !job.is_pending() && !input.automatic.borrow().running()
                    };
                    if allowed {
                        input.forward.set(!input.forward.get());
                        controls(hwnd, input, false);
                    }
                }
                106 => {
                    if input.automatic.borrow().running() {
                        input.automatic.borrow_mut().stop();
                        let pending = input.job.borrow().is_pending();
                        controls(hwnd, input, pending);
                        status(
                            hwnd,
                            if pending {
                                tr("long-capture-stop-wait")
                            } else {
                                tr("long-capture-auto-stopped")
                            },
                        );
                    } else {
                        let allowed = {
                            let job = input.job.borrow();
                            job.can_scroll() && !job.is_pending()
                        };
                        if allowed {
                            input
                                .automatic
                                .borrow_mut()
                                .start(std::time::Instant::now());
                            request_auto(hwnd, input);
                        }
                    }
                }
                command @ (101 | 102 | 105) => {
                    if input.automatic.borrow().running()
                        || (input.recording.running() && command != 102)
                    {
                        return 1;
                    }
                    let dispatched = {
                        let mut job = input.job.borrow_mut();
                        if command == 105 {
                            job.scroll_capture(input.forward.get())
                        } else if command == 102 {
                            job.preview()
                        } else {
                            job.capture()
                        }
                    };
                    if dispatched.is_ok() {
                        waiting(hwnd, input);
                    }
                }
                _ => return 0,
            }
            1
        }
        WM_TIMER if wp.0 == TIMER => {
            let reply = input.job.borrow_mut().take_ready();
            if let Some(reply) = reply {
                let _ = KillTimer(Some(hwnd), TIMER);
                let handled = recording::completed(hwnd, input, &reply.completion);
                let compose_after = finish::completed(input, &reply.completion, handled);
                let moved = match movement::commit(hwnd, input, &reply.completion) {
                    Ok(moved) => moved,
                    Err(error) => {
                        ui::abort_error(hwnd, input, "long-capture-outline-update-failed", error);
                        return 1;
                    }
                };
                let mut next = input
                    .automatic
                    .borrow_mut()
                    .completed(&reply.completion, reply.snapshot.confirmed_edges.is_some());
                if moved
                    && !input.recording.has_panoramic()
                    && next == automatic::Next::Stop
                    && !input.finish.pending()
                    && !input.movement.queued()
                {
                    next = automatic::Next::Preview;
                }
                controls(hwnd, input, false);
                match reply.completion {
                    Completion::Prepared(_) => {
                        // This dialog never queues a file export; discard any unexpected staged write.
                        ui::abort_error(hwnd, input, "long-capture-stitch-failed", E_UNEXPECTED);
                        return 1;
                    }
                    Completion::PanoramicPreview(Ok(mm)) => {
                        overlay::zoom::accept(input, mm);
                        overlay::refresh(hwnd);
                    }
                    Completion::PanoramicPreview(Err(error)) => {
                        ui::status_error(hwnd, "long-capture-preview-failed", format!("{error:?}"))
                    }
                    Completion::Preview(Ok(crate::long_capture::Composite {
                        width,
                        height,
                        pixels,
                        ..
                    }))
                    | Completion::SpatialPreview(Ok(crate::long_capture::SpatialComposite {
                        width,
                        height,
                        pixels,
                        ..
                    })) => {
                        let prepared = preview::prepare(Image {
                            width,
                            height,
                            pixels,
                        });
                        match prepared {
                            Ok(image) => *input.preview.borrow_mut() = Some(image),
                            Err(error) => {
                                input.finish.retry();
                                input.automatic.borrow_mut().stop();
                                input.recording.stop();
                                controls(hwnd, input, false);
                                ui::status_error(
                                    hwnd,
                                    "long-capture-preview-failed",
                                    format!("{error:?}"),
                                );
                                return 1;
                            }
                        }
                        if let Ok(control) = GetDlgItem(Some(hwnd), 104) {
                            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(
                                Some(control),
                                None,
                                true,
                            );
                        }
                        frame_status(hwnd, input, reply.snapshot.frame_count);
                    }
                    Completion::Compose(Ok(crate::long_capture::Composite {
                        width,
                        height,
                        pixels,
                        ..
                    }))
                    | Completion::SpatialCompose(Ok(crate::long_capture::SpatialComposite {
                        width,
                        height,
                        pixels,
                        ..
                    })) => {
                        *input.output.borrow_mut() = Some(Image {
                            width,
                            height,
                            pixels,
                        });
                        input.finish.close();
                        overlay::end(hwnd, input, 1);
                        return 1;
                    }
                    Completion::Append(Ok(Append::Added { .. }))
                    | Completion::SpatialAppend(Ok(crate::long_capture::SpatialAppend::Added {
                        ..
                    })) => {
                        // Recording owns both the immediate viewport update and the later bitmap.
                        if !input.recording.enabled() {
                            clear_preview(hwnd, input);
                            frame_status(hwnd, input, reply.snapshot.frame_count);
                        }
                    }
                    Completion::Append(Ok(Append::Duplicate))
                    | Completion::SpatialAppend(Ok(
                        crate::long_capture::SpatialAppend::Duplicate,
                    )) => {
                        if !input.recording.enabled() {
                            status(hwnd, tr("long-capture-unchanged"));
                        }
                    }
                    Completion::Append(Ok(Append::Rejected(_)))
                    | Completion::SpatialAppend(Ok(
                        crate::long_capture::SpatialAppend::Rejected(_),
                    )) => {
                        if !input.recording.enabled() {
                            status(hwnd, tr("long-capture-overlap-failed"));
                        }
                    }
                    Completion::Append(Err(error))
                    | Completion::SpatialAppend(Err(error))
                    | Completion::SpatialCompose(Err(error))
                    | Completion::SpatialPreview(Err(error))
                    | Completion::Compose(Err(error))
                    | Completion::Preview(Err(error)) => {
                        if !handled {
                            ui::capture_error(hwnd, input, reply.snapshot, error);
                        }
                    }
                    Completion::CaptureFailed(error) => {
                        if !handled {
                            ui::status_error(hwnd, "long-capture-failed", error);
                        }
                    }
                    Completion::WorkerStopped => {
                        *input.error.borrow_mut() = Some(tr("long-capture-worker-stopped").into());
                        close(hwnd, input);
                    }
                }
                if compose_after {
                    finish::compose(hwnd, input);
                    return 1;
                }
                match next {
                    automatic::Next::Scroll => request_auto(hwnd, input),
                    automatic::Next::Preview => {
                        let result = input.job.borrow_mut().preview();
                        if result.is_ok() {
                            waiting(hwnd, input);
                        } else {
                            input.automatic.borrow_mut().stop();
                            controls(hwnd, input, false);
                            status(hwnd, tr("long-capture-auto-preview-failed"));
                        }
                    }
                    automatic::Next::Stop => {}
                }
            }
            recording::drive(hwnd, input);
            1
        }
        WM_MOUSEACTIVATE if input.modeless.get() => {
            SetWindowLongPtrW(
                hwnd,
                WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32),
                MA_NOACTIVATE as isize,
            );
            MA_NOACTIVATE as isize
        }
        WM_DRAWITEM if wp.0 == 104 && lp.0 != 0 => {
            let item = &*(lp.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT);
            preview::paint(item, input.preview.borrow().as_ref());
            1
        }
        WM_DRAWITEM if lp.0 != 0 => overlay::sidecar_ui::handle_draw_item(wp, lp, input),
        _ => 0,
    }
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "long_capture_dialog_finish_tests.rs"]
mod finish_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "long_capture_dialog_modal_tests.rs"]
mod modal_tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "long_capture_dialog_tests.rs"]
mod tests;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "long_capture_dialog_timer_tests.rs"]
mod timer_tests;
