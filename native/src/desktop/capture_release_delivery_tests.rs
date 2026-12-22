//! Release-capture ordering and cancellation contracts; no user-desktop capture.
use super::*;
use std::cell::Cell;

#[test]
fn final_pixels_are_sampled_after_selection_not_from_shortcut_time() {
    let color = Cell::new(10u8);
    let result = acquire_with(
        true,
        || {
            assert_eq!(color.get(), 10);
            color.set(200);
            Ok(Some(SelectedCapture::plain(
                RECT {
                    left: -40,
                    top: 20,
                    right: -36,
                    bottom: 23,
                },
                Intent::Pin,
            )))
        },
        || Ok(true),
        || panic!("A new pin does not replace the source document"),
        |selected| {
            let screen = selected.screen;
            assert_eq!(screen.left, -40);
            assert_eq!(
                (screen.right - screen.left, screen.bottom - screen.top),
                (4, 3)
            );
            Ok(Some(color.get()))
        },
    )
    .unwrap();
    assert_eq!(result, Some(200));
}

#[test]
fn cancellation_and_selector_failure_never_start_capture() {
    assert!(acquire_with(
        false,
        || Ok(None),
        || panic!("Cancellation must not validate an owner"),
        || panic!("Cancellation must not prompt"),
        |_| -> Result<Option<()>> { panic!("Cancelled selection must not capture") }
    )
    .unwrap()
    .is_none());
    let error = acquire_with(
        false,
        || Err(Error::new(E_ABORT, "Selection interrupted")),
        || panic!("Failed selection must not validate an owner"),
        || panic!("Failed selection must not prompt"),
        |_| -> Result<Option<()>> { panic!("Failed selection must not capture") },
    )
    .unwrap_err();
    assert_eq!(error.code(), E_ABORT);
}

#[test]
fn selected_rectangle_keeps_physical_negative_coordinates_and_rejects_overflow() {
    assert_eq!(
        screen(POINT { x: -1920, y: -200 }, 300, 400).unwrap(),
        RECT {
            left: -1920,
            top: -200,
            right: -1620,
            bottom: 200
        }
    );
    assert!(screen(POINT { x: i32::MAX, y: 0 }, 1, 1).is_err());
    assert!(screen(POINT { x: 0, y: i32::MAX }, 1, 1).is_err());
    assert!(screen(POINT::default(), 0, 1).is_err());
}

#[test]
fn only_a_selected_replacement_prompts_and_declining_never_acquires_pixels() {
    for (new_pin, intent, accept, prompts, captures) in [
        (false, Intent::Pin, true, true, true),
        (false, Intent::Pin, false, true, false),
        (false, Intent::CopyOnly, false, false, true),
        (false, Intent::ExportDialog, false, false, true),
        (false, Intent::QuickAccess, false, false, true),
        (false, Intent::PinAndEdit, false, false, true),
        (true, Intent::Pin, false, false, true),
    ] {
        let selected = Cell::new(false);
        let prompted = Cell::new(false);
        let target = RECT {
            left: -20,
            top: 10,
            right: -12,
            bottom: 18,
        };
        let picked = acquire_with(
            new_pin,
            || {
                selected.set(true);
                Ok(Some(SelectedCapture::plain(target, intent)))
            },
            || Ok(true),
            || {
                assert!(
                    selected.get(),
                    "destructive confirmation preceded selection"
                );
                prompted.set(true);
                accept
            },
            |s| {
                assert!(selected.get());
                assert_eq!(prompted.get(), prompts, "{intent:?}");
                Ok(Some((s.screen, s.intent)))
            },
        )
        .unwrap();
        assert_eq!(prompted.get(), prompts, "{intent:?}");
        assert_eq!(picked, captures.then_some((target, intent)), "{intent:?}");
    }
}

fn hdr() -> crate::capture_dynamic::Outcome {
    use crate::{
        capture_color::ScRgb,
        capture_dynamic::{Backend, Frame, Outcome},
    };
    let bytes = [0x4000u16; 4]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    let source = ScRgb::new(&bytes, 1, 1, 8).unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    Outcome {
        backend: Backend::Wgc,
        frame: Frame::Hdr {
            image: source.to_hdr(0.01, 1000.0, 1.0, &stop).unwrap(),
            preview: source.to_sdr(320.0, 1.0, &stop).unwrap(),
        },
        reason: None,
        downgraded: false,
        display: None,
        diagnostic: None,
    }
}

#[test]
fn direct_outputs_reuse_checked_hdr_preview_without_requesting_a_document_cache() {
    use crate::capture_dynamic::Frame;
    let area = RECT {
        left: -3,
        top: 7,
        right: -2,
        bottom: 8,
    };
    for intent in [Intent::CopyOnly, Intent::ExportDialog, Intent::QuickAccess] {
        let outcome = hdr();
        let Frame::Hdr { image, preview } = &outcome.frame else {
            unreachable!()
        };
        let original = image.rgb16_be.downgrade();
        let shared = preview.pixels.clone();
        let delivery = prepare_with(
            area,
            false,
            intent,
            || Ok(Some(outcome)),
            |_| panic!("direct output must not resolve a profile or stage an HDR original"),
        )
        .unwrap()
        .unwrap();
        let image = match (intent, delivery) {
            (Intent::CopyOnly, Delivery::Copy(image, origin)) => {
                assert_eq!(origin, POINT { x: -3, y: 7 });
                image
            }
            (Intent::ExportDialog, Delivery::Export(image)) => image,
            (
                Intent::QuickAccess,
                Delivery::QuickAccess {
                    image,
                    origin,
                    remember_rect,
                    meta: None,
                },
            ) => {
                assert_eq!(origin, POINT { x: -3, y: 7 });
                assert_eq!(remember_rect, Some(area));
                image
            }
            _ => panic!("incorrect delivery for {intent:?}"),
        };
        assert_eq!((image.width, image.height), (1, 1));
        assert!(image.pixels.same_storage(&shared) && original.upgrade().is_none());
        assert_eq!(&image.pixels[..], &[188, 188, 188, 255]);
    }
    for intent in [Intent::Pin, Intent::PinAndEdit] {
        let rejected = prepare_with(
            area,
            false,
            intent,
            || panic!("a pin must prepare the original"),
            |_| Err(Error::new(E_FAIL, "Profile unavailable")),
        );
        assert!(matches!(rejected, Err(error) if error.code() == E_FAIL));
    }
}

#[test]
fn direct_output_rejects_mismatched_selection_and_malformed_frame_bytes() {
    use crate::capture_dynamic::Frame;
    let area = RECT {
        left: -3,
        top: 7,
        right: -2,
        bottom: 8,
    };
    for invalid in ["selection", "preview", "original"] {
        let mut outcome = hdr();
        let Frame::Hdr { image, preview } = &mut outcome.frame else {
            unreachable!()
        };
        let mut selected = area;
        match invalid {
            "selection" => selected.right += 1,
            "preview" => preview.pixels = vec![255; 3].into(),
            _ => image.rgb16_be = vec![0; 5].into(),
        }
        let rejected = prepare_with(
            selected,
            false,
            Intent::CopyOnly,
            || Ok(Some(outcome)),
            |_| panic!("not a pin"),
        );
        assert!(
            matches!(rejected, Err(error) if error.code() == E_INVALIDARG),
            "{invalid}"
        );
    }
}
