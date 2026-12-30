//! Automatic turns and stable output after the envelope expands.
use super::*;
#[test]
fn physical_navigation_turns_without_inventing_page_motion() {
    let cancel = AtomicBool::new(false);
    let mut s = PanoramicSession::new(
        crop_world(500, 500, 160, 120),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    for (x, y, axis, mode) in [
        (20, 0, Axis::Horizontal, LongCaptureMode::Auto1D),
        (20, 20, Axis::Vertical, LongCaptureMode::Panoramic2D),
    ] {
        assert_eq!(
            s.append_on_axis(
                crop_world(500 + x, 500 + y, 160, 120),
                if y == 0 { (20, 0) } else { (0, 20) },
                Some(axis),
                &cancel
            )
            .unwrap(),
            SpatialAppend::Added {
                x: x.into(),
                y: y.into()
            }
        );
        assert_eq!(s.mode(), mode);
        assert_eq!(s.detected_axis(), None);
        assert!(s.sticky_enabled());
    }
}

#[test]
fn world_trim_matches_pixels_after_turn_and_negative_growth() {
    let cancel = AtomicBool::new(false);
    let mut s = PanoramicSession::new(
        crop_world(500, 500, 160, 120),
        Default::default(),
        OutputTarget::Document,
    )
    .unwrap();
    let trim = crate::long_capture::ManualTrim {
        right: Some(110),
        top: Some(13),
        ..Default::default()
    };
    s.set_manual_trim(trim);
    s.append(crop_world(500, 532, 160, 120), &cancel).unwrap();
    s.append_on_axis(
        crop_world(470, 532, 160, 120),
        (0, 0),
        Some(Axis::Horizontal),
        &cancel,
    )
    .unwrap();
    assert_eq!(s.mode(), LongCaptureMode::Panoramic2D);
    let map = s.preview_minimap(&cancel).unwrap();
    for mode in [
        PanoramicCropMode::MaxCompleteRect,
        PanoramicCropMode::FullEnvelopeTransparent,
        PanoramicCropMode::FullEnvelopeBackgroundFill,
    ] {
        s.set_crop_mode(mode);
        let out = s.compose(&cancel).unwrap();
        assert_eq!(
            (out.x, out.y, out.width, out.height),
            map.effective_output_rect(mode, trim)
        );
        assert_eq!(out.x + i64::from(out.width), 110);
        if mode == PanoramicCropMode::MaxCompleteRect {
            assert_eq!(
                &*out.pixels,
                crop_world(
                    500 + out.x as i32,
                    500 + out.y as i32,
                    out.width,
                    out.height
                )
                .bytes()
            );
        } else {
            assert_eq!((out.x, out.y, out.width, out.height), (-30, 13, 140, 139));
        }
    }
}

#[test]
fn long_capture_turns_and_retraces_odd_pixel_offsets_with_default_sticky() {
    let cancel = AtomicBool::new(false);
    let frame = |x, y| crop_world(500 + x, 500 + y, 212, 164);
    let mut session = PanoramicSession::new(
        frame(0, 0),
        LongCapturePrefs::default(),
        OutputTarget::Document,
    )
    .unwrap();
    assert!(matches!(
        session.append(frame(7, 39), &cancel).unwrap(),
        SpatialAppend::Rejected(_)
    ));
    assert_eq!(session.position(), (0, 0));
    assert_eq!(
        session.append(frame(0, 53), &cancel).unwrap(),
        SpatialAppend::Added { x: 0, y: 53 }
    );
    assert_eq!(
        session.append(frame(99, 53), &cancel).unwrap(),
        SpatialAppend::Added { x: 99, y: 53 }
    );
    assert_eq!(session.mode(), LongCaptureMode::Panoramic2D);
    for (x, y) in [(112, -10), (31, -51), (-15, 17), (0, 0)] {
        assert_eq!(
            session.append(frame(x, y), &cancel).unwrap(),
            SpatialAppend::Added {
                x: x.into(),
                y: y.into()
            }
        );
    }
    let map = session.preview_minimap(&cancel).unwrap();
    assert!(map.loop_closed && map.has_holes);
    assert_eq!(map.envelope_size, (339, 268));
    assert_eq!(map.active_viewport, (0, 0, 212, 164));
    let out = session.compose(&cancel).unwrap();
    assert_eq!(
        &out.pixels[..],
        crop_world(
            500 + out.x as i32,
            500 + out.y as i32,
            out.width,
            out.height
        )
        .bytes()
    );
}
