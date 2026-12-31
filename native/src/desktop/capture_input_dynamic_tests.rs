use super::*;
use crate::desktop::capture_boolean_mask_delivery::SelectedCapture;
#[test]
fn recording_delivery_retains_unknown_axis_and_source_rectangle() {
    unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let state = State::new(None, true).unwrap();
        let window = window();
        crate::desktop::quick_access_actions::deliver_long_recording(
            window.0,
            &state,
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
                translate: false,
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
                translate: false,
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
        for intent in [Intent::PinAndEdit, Intent::PinAndTranslate] {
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
                    || Ok(Some(SelectedCapture::plain(region, intent))),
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
            assert!(pin.capture_source.is_some());
            assert_eq!(pin.edit_on_open, intent == Intent::PinAndEdit);
            assert_eq!(pin.translate_on_open, intent == Intent::PinAndTranslate);
            assert_eq!(pin.capture_origin, Some(POINT { x: -30, y: 10 }));
        }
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
                translate: false,
                remember_rect: None,
            }))
        });
        assert!(result.is_err());
        assert!(state.open_job.borrow().is_none());
        assert!(state.new_pin.borrow().is_none());
    }
}
