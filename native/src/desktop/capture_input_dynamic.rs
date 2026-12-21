//! Final capture after release selection; ordinary selections do not pre-capture pixels, preserving original dynamic range and delivery transactions.
use super::*;
use crate::desktop::capture_boolean_mask_delivery::{self, SelectedCapture};
pub(super) enum Delivery {
    Copy(Image, POINT),
    Export(Image),
    SilentOcr(Image, POINT),
    QuickSave(Image, POINT),
    Delayed(Image, POINT),
    Recording(super::long_capture_dialog::Output),
    Image(Image, Option<POINT>),
    Long(Image, POINT, crate::long_capture::Axis, (u32, u32)),
    Prepared {
        prepared: Box<crate::capture_job::PreparedCapture>,
        origin: POINT,
        meta: Option<crate::desktop::capture_window_meta::Meta>,
        edit: bool,
        remember_rect: Option<RECT>,
    },
}
pub(super) fn recording_context(
    output: &super::long_capture_dialog::Output,
) -> Result<(POINT, crate::capture_job::Context)> {
    let origin = POINT {
        x: output.source_region.left,
        y: output.source_region.top,
    };
    let width = u32::try_from(output.source_region.width)
        .map_err(|_| Error::new(E_INVALIDARG, "Invalid recorded capture width"))?;
    let height = u32::try_from(output.source_region.height)
        .map_err(|_| Error::new(E_INVALIDARG, "Invalid recorded capture height"))?;
    screen(origin, width, height)?;
    let mut context = crate::capture_job::Context::region(Some(origin), width, height, "gdi");
    context.kind = crate::session_capture::Kind::Long;
    context.axis = output.axis.map(|axis| match axis {
        crate::long_capture::Axis::Vertical => crate::session_capture::Axis::Vertical,
        crate::long_capture::Axis::Horizontal => crate::session_capture::Axis::Horizontal,
    });
    context.recording = Some(crate::session_capture::Recording {
        frame_count: output.frame_count,
        direction: output.direction.map(|direction| match direction {
            crate::long_capture::Direction::Up => crate::session_capture::Direction::Up,
            crate::long_capture::Direction::Down => crate::session_capture::Direction::Down,
            crate::long_capture::Direction::Left => crate::session_capture::Direction::Left,
            crate::long_capture::Direction::Right => crate::session_capture::Direction::Right,
        }),
        spatial_position: output.spatial_position.map(|(x, y)| [x, y]),
    });
    Ok((origin, context))
}
fn screen(origin: POINT, width: u32, height: u32) -> Result<RECT> {
    crate::viewport::checked_image_bytes(width, height)
        .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid capture region dimensions"))?;
    let right = i32::try_from(i64::from(origin.x) + i64::from(width))
        .map_err(|_| Error::new(E_INVALIDARG, "Capture region overflows desktop coordinates"))?;
    let bottom = i32::try_from(i64::from(origin.y) + i64::from(height))
        .map_err(|_| Error::new(E_INVALIDARG, "Capture region overflows desktop coordinates"))?;
    Ok(RECT {
        left: origin.x,
        top: origin.y,
        right,
        bottom,
    })
}
pub(super) fn acquire_with<T>(
    new_pin: bool,
    select: impl FnOnce() -> Result<Option<SelectedCapture>>,
    owner: impl Fn() -> Result<bool>,
    confirm_replace: impl FnOnce() -> bool,
    capture: impl FnOnce(SelectedCapture) -> Result<Option<T>>,
) -> Result<Option<T>> {
    let Some(selected) = select()? else {
        return Ok(None);
    };
    if !owner()? {
        return Ok(None);
    }
    // Both the selector and the discard prompt pump messages. Never prompt for
    // another document or acquire pixels on an expired confirmation.
    if !new_pin && selected.intent == Intent::Pin && (!confirm_replace() || !owner()?) {
        return Ok(None);
    }
    capture(selected)
}
pub(super) unsafe fn prepare(
    hwnd: HWND,
    state: &State,
    selected: SelectedCapture,
) -> Result<Option<Delivery>> {
    let intent = selected.intent;
    let remember_rect = selected.boolean_mask.is_none().then_some(selected.screen);
    let wincap = state.interaction_extras.get().window_capture;
    let (clean_target, screen) = crate::desktop::capture_window_clean::resolve_selection(
        wincap,
        selected.boolean_mask.is_some(),
        selected.window_target,
        selected.screen,
    );
    let mask = std::cell::Cell::new(selected.boolean_mask);
    let mode = crate::capture_dynamic::Mode::parse(
        std::env::var("OTTER_CAPTURE_DYNAMIC_RANGE").ok().as_deref(),
    );
    // The selector (and any replacement confirmation) must leave the compositor before sampling.
    crate::desktop::smoke_timing::run("capture-release-flush", || DwmFlush())?;
    let clean = clean_target.is_some();
    let shadow = clean && wincap.soft_shadow;
    let mut delivery = prepare_with(
        screen,
        clean,
        intent,
        || {
            crate::desktop::smoke_timing::run("capture-acquire-preview", || {
                capture_boolean_mask_delivery::wait_quick_selection(
                    hwnd,
                    screen,
                    mode,
                    mask.take(),
                    clean_target,
                    wincap.soft_shadow,
                )
            })
            .map_err(|error| Error::new(E_FAIL, error))
        },
        |origin| {
            let root = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
            let local = std::env::var_os("LOCALAPPDATA");
            let profile =
                crate::settings_profile::select(None, root.as_deref(), local.as_deref(), false)
                    .map_err(|error| Error::new(E_FAIL, error))?
                    .and_then(|selection| selection.path.parent().map(|path| path.to_owned()))
                    .ok_or_else(|| Error::new(E_FAIL, "Missing native capture profile"))?;
            let meta = crate::desktop::capture_window_meta::region(
                state,
                origin,
                screen.right.abs_diff(screen.left),
                screen.bottom.abs_diff(screen.top),
            );
            crate::desktop::smoke_timing::run("capture-acquire-and-stage", || {
                let req = crate::desktop::capture::CachedRequest {
                    screen,
                    mode,
                    standard_region: true,
                    gain: 1.0,
                    profile,
                    stem: "Otter_hdr_capture".into(),
                    policy: state.cache_policy.get(),
                };
                capture_boolean_mask_delivery::wait_cached_selection(
                    hwnd,
                    req,
                    mask.take(),
                    clean_target,
                    wincap.soft_shadow,
                )
            })
            .map(|result| result.map(|prepared| (prepared, meta)))
            .map_err(|error| Error::new(E_FAIL, error))
        },
    )?;
    if let Some(Delivery::Prepared {
        remember_rect: remember,
        origin,
        ..
    }) = &mut delivery
    {
        *remember = remember_rect;
        *origin = crate::desktop::capture_window_clean::pin_origin(screen, clean, shadow);
    }
    Ok(delivery)
}
fn prepare_with(
    screen: RECT,
    clean: bool,
    intent: Intent,
    direct: impl FnOnce() -> Result<Option<crate::capture_dynamic::Outcome>>,
    document: impl FnOnce(
        POINT,
    ) -> Result<
        Option<(
            crate::capture_job::PreparedCapture,
            Option<crate::desktop::capture_window_meta::Meta>,
        )>,
    >,
) -> Result<Option<Delivery>> {
    let origin = POINT {
        x: screen.left,
        y: screen.top,
    };
    match intent {
        Intent::Pin | Intent::PinAndEdit => {
            Ok(
                document(origin)?.map(|(prepared, meta)| Delivery::Prepared {
                    prepared: Box::new(prepared),
                    origin,
                    meta,
                    edit: intent == Intent::PinAndEdit,
                    remember_rect: Some(screen),
                }),
            )
        }
        Intent::CopyOnly | Intent::ExportDialog | Intent::SilentOcr | Intent::QuickSave => {
            direct()?
                .map(|outcome| {
                    let frame = crate::desktop::capture_window_clean::checked_preview(
                        outcome.frame,
                        screen,
                        clean,
                    )
                    .map_err(|_| Error::new(E_INVALIDARG, "Invalid capture preview"))?;
                    let image = Image {
                        width: frame.width,
                        height: frame.height,
                        pixels: frame.pixels,
                    };
                    Ok(match intent {
                        Intent::CopyOnly => Delivery::Copy(image, origin),
                        Intent::ExportDialog => Delivery::Export(image),
                        Intent::SilentOcr => Delivery::SilentOcr(image, origin),
                        Intent::QuickSave => Delivery::QuickSave(image, origin),
                        _ => unreachable!(),
                    })
                })
                .transpose()
        }
    }
}
#[cfg(test)]
#[path = "capture_release_delivery_tests.rs"]
mod release_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::capture_boolean_mask_delivery::SelectedCapture;
    #[test]
    fn recording_delivery_retains_unknown_axis_and_source_rectangle() {
        unsafe {
            let _apartment = crate::desktop::Apartment::new().unwrap();
            let state = State::new(None, true).unwrap();
            let window = window();
            run_delivery(window.0, &state, true, |_| {
                Ok(Some(Delivery::Recording(
                    super::super::long_capture_dialog::Output {
                        image: Image {
                            width: 1,
                            height: 1,
                            pixels: vec![255; 4].into(),
                        },
                        axis: None,
                        direction: None,
                        spatial_position: None,
                        frame_count: 1,
                        source_region: crate::desktop::long_capture_source::Region {
                            left: -30,
                            top: 10,
                            width: 1,
                            height: 1,
                        },
                    },
                )))
            })
            .unwrap();
            super::super::super::open_job::finish(window.0, &state, true);
            let documents = state.new_pin.borrow_mut().take().unwrap();
            let metadata = documents[0].capture_source.as_ref().unwrap().metadata();
            assert_eq!(metadata["otterNativeRecording"]["frameCount"], 1);
            assert!(metadata.get("scrollAxis").is_none());
            assert_eq!(metadata["sourceRect"]["x"], -30.0);
        }
    }
    fn prepared() -> crate::capture_job::PreparedCapture {
        crate::capture_job::PreparedCapture::prepare(
            crate::capture_dynamic::Outcome {
                backend: crate::capture_dynamic::Backend::Gdi,
                frame: crate::capture_dynamic::Frame::Sdr(crate::capture_color::SdrFrame {
                    width: 1,
                    height: 1,
                    pixels: vec![188, 188, 188, 255].into(),
                }),
                reason: Some(crate::capture_dynamic::Reason::ExplicitSdr),
                downgraded: false,
                display: None,
                diagnostic: None,
            },
            std::path::Path::new("C:/unused-sdr-capture-profile"),
            "fixture",
            Default::default(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap()
    }
    #[test]
    fn capture_delivery_is_ready_without_waiting_for_the_open_timer() {
        unsafe {
            let _apartment = crate::desktop::Apartment::new().unwrap();
            let state = State::new(None, true).unwrap();
            let window = window();
            let start = std::time::Instant::now();
            run_delivery(window.0, &state, true, |_| {
                Ok(Some(Delivery::Prepared {
                    prepared: Box::new(prepared()),
                    origin: POINT::default(),
                    meta: None,
                    edit: false,
                    remember_rect: None,
                }))
            })
            .unwrap();
            eprintln!(
                "capture-delivery-ready: elapsed_us={}",
                start.elapsed().as_micros()
            );
            assert!(
                state.new_pin.borrow().is_some(),
                "A finished capture must not wait for OPEN_TIMER"
            );
            assert!(state.open_job.borrow().is_none());
        }
    }
    unsafe fn window() -> crate::desktop::Window {
        crate::desktop::Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("capture delivery fixture"),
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
        )
    }
    #[test]
    fn prepared_region_delivery_opens_new_pin_with_source_and_origin() {
        unsafe {
            let _apartment = crate::desktop::Apartment::new().unwrap();
            let state = State::new(None, true).unwrap();
            let window = window();
            run_delivery(window.0, &state, true, |_| {
                Ok(Some(Delivery::Prepared {
                    prepared: Box::new(prepared()),
                    origin: POINT { x: -30, y: 10 },
                    meta: None,
                    edit: false,
                    remember_rect: None,
                }))
            })
            .unwrap();
            super::super::super::open_job::finish(window.0, &state, true);
            let documents = state.new_pin.borrow_mut().take().unwrap();
            assert_eq!(documents.len(), 1);
            assert_eq!(documents[0].capture_origin.unwrap().x, -30);
            assert_eq!(documents[0].image.pixels[0], 188);
            assert_eq!(
                documents[0].capture_source.as_ref().unwrap().reason,
                Some(crate::capture_dynamic::Reason::ExplicitSdr)
            );
        }
    }
    #[test]
    fn edit_release_from_replace_command_queues_a_new_editable_pin_and_keeps_source() {
        unsafe {
            let _apartment = crate::desktop::Apartment::new().unwrap();
            let state = State::new(None, true).unwrap();
            let window = window();
            let source = state.canvas.borrow().editor.document_stamp();
            let region = RECT {
                left: -30,
                top: 10,
                right: -29,
                bottom: 11,
            };
            run_delivery(window.0, &state, false, |owner| {
                acquire_with(
                    false,
                    || Ok(Some(SelectedCapture::plain(region, Intent::PinAndEdit))),
                    owner,
                    || panic!("editing a new pin must not request discard"),
                    |selected| {
                        prepare_with(
                            selected.screen,
                            false,
                            selected.intent,
                            || panic!("not a flat output"),
                            |_| Ok(Some((prepared(), None))),
                        )
                    },
                )
            })
            .unwrap();
            assert!(source.matches(&state.canvas.borrow().editor));
            let pins = state.new_pin.borrow();
            let [pin] = pins.as_deref().unwrap() else {
                panic!("expected exactly one new pin")
            };
            assert!(pin.edit_on_open && pin.capture_source.is_some());
            assert_eq!(pin.capture_origin, Some(POINT { x: -30, y: 10 }));
        }
    }
    #[test]
    fn long_delivery_preserves_initial_viewport_not_stitched_output_dimensions() {
        unsafe {
            let _apartment = crate::desktop::Apartment::new().unwrap();
            let state = State::new(None, true).unwrap();
            let window = window();
            run_delivery(window.0, &state, true, |_| {
                Ok(Some(Delivery::Long(
                    Image {
                        width: 3,
                        height: 1,
                        pixels: vec![255; 12].into(),
                    },
                    POINT { x: -30, y: 10 },
                    crate::long_capture::Axis::Horizontal,
                    (1, 1),
                )))
            })
            .unwrap();
            super::super::super::open_job::finish(window.0, &state, true);
            let documents = state.new_pin.borrow_mut().take().unwrap();
            let metadata = documents[0].capture_source.as_ref().unwrap().metadata();
            assert_eq!(documents[0].image.width, 3);
            assert_eq!(metadata["sourceRect"]["w"], 1.0);
            assert_eq!(metadata["sourceRect"]["x"], -30.0);
            assert_eq!(metadata["kind"], "long");
            assert_eq!(metadata["scrollAxis"], "horizontal");
            assert_eq!(metadata["captureBackend"], "gdi");
        }
    }
    #[test]
    fn recorded_delivery_preserves_unknown_axis_and_rejects_invalid_metadata_before_worker() {
        unsafe {
            let _apartment = crate::desktop::Apartment::new().unwrap();
            let state = State::new(None, true).unwrap();
            let window = window();
            let origin = POINT { x: -30, y: 10 };
            let context = |count| {
                let mut value = crate::capture_job::Context::region(Some(origin), 1, 1, "gdi");
                value.kind = crate::session_capture::Kind::Long;
                value.recording = Some(crate::session_capture::Recording {
                    frame_count: count,
                    direction: None,
                    spatial_position: None,
                });
                value
            };
            let image = || Image {
                width: 1,
                height: 1,
                pixels: vec![255; 4].into(),
            };
            assert!(super::super::super::open_job::start_long_context(
                window.0,
                &state,
                image(),
                origin,
                context(0)
            )
            .is_err());
            assert!(state.open_job.borrow().is_none());
            assert!(state.new_pin.borrow().is_none());
            super::super::super::open_job::start_long_context(
                window.0,
                &state,
                image(),
                origin,
                context(1),
            )
            .unwrap();
            super::super::super::open_job::finish(window.0, &state, true);
            let documents = state.new_pin.borrow_mut().take().unwrap();
            let metadata = documents[0].capture_source.as_ref().unwrap().metadata();
            assert_eq!(metadata["otterNativeRecording"]["frameCount"], 1);
            assert!(metadata.get("scrollAxis").is_none());
            assert_eq!(metadata["sourceRect"]["x"], -30.0);
        }
    }
    #[test]
    fn document_change_during_wait_rejects_prepared_delivery_before_opening() {
        unsafe {
            let _apartment = crate::desktop::Apartment::new().unwrap();
            let state = State::new(None, true).unwrap();
            let window = window();
            let result = run_delivery(window.0, &state, false, |_| {
                state.canvas.borrow_mut().editor = crate::editor::Editor::default();
                Ok(Some(Delivery::Prepared {
                    prepared: Box::new(prepared()),
                    origin: POINT::default(),
                    meta: None,
                    edit: false,
                    remember_rect: None,
                }))
            });
            assert!(result.is_err());
            assert!(state.open_job.borrow().is_none());
            assert!(state.new_pin.borrow().is_none());
        }
    }
}
