use super::*;

#[test]
fn sop_document_enforces_64_step_cap_and_renumbers_cleanly() {
    let mut doc = SopDocument::new("Guide");
    for i in 1..=MAX_SOP_STEPS {
        let id = doc
            .push(
                format!("Step {i}"),
                "",
                format!("step-{i:02}.png"),
                (800, 600),
                (100, 100),
                None,
                StepCropMode::Focus,
            )
            .expect("within cap");
        assert_eq!(id, i as u64);
    }
    assert!(doc.is_full());
    assert!(doc
        .push(
            "Overflow",
            "",
            "step-65.png",
            (800, 600),
            (100, 100),
            None,
            StepCropMode::Focus,
        )
        .is_none());

    assert!(doc.move_step(2, 0));
    assert_eq!(doc.steps[0].title, "Step 3");
    assert!(!doc.move_step(0, 0));
    assert!(!doc.move_step(0, 99));

    assert_eq!(doc.delete(1).unwrap().title, "Step 1");
    assert_eq!(doc.steps.len(), MAX_SOP_STEPS - 1);
    assert!(doc.steps[0].note.is_empty());
    assert!(doc.delete(99).is_none());

    let removed = doc.delete(0).unwrap();
    assert_eq!(removed.title, "Step 3");
    assert_eq!(doc.steps.len(), MAX_SOP_STEPS - 2);
}

#[test]
fn sop_focus_crop_clamps_to_frame_bounds() {
    let corner = compute_focus_crop((1000, 800), (10, 10), None);
    assert_eq!((corner.x, corner.y), (0, 0));
    assert!(corner.right() <= 1000 && corner.bottom() <= 800);

    let far = compute_focus_crop(
        (1000, 800),
        (995, 795),
        Some(SopRect {
            x: 960,
            y: 770,
            width: 38,
            height: 28,
        }),
    );
    assert_eq!(far.right(), 1000);
    assert_eq!(far.bottom(), 800);

    let small = compute_focus_crop((320, 200), (160, 100), None);
    assert_eq!(
        small,
        SopRect {
            x: 0,
            y: 0,
            width: 320,
            height: 200
        }
    );
}

#[test]
fn sop_overlay_paints_accent_box_and_serial_badge() {
    let mut buf = vec![20u8; 200 * 160 * 4];
    render_step_overlay(
        &mut buf,
        (200, 160),
        12,
        (100, 80),
        Some(SopRect {
            x: 60,
            y: 50,
            width: 80,
            height: 40,
        }),
    );
    let top_border = (50 * 200 + 100) * 4;
    assert_eq!(&buf[top_border..top_border + 4], &[0x38, 0xFF, 0xD9, 0xFF]);
}

#[test]
fn sop_focus_ignores_containers_and_stale_hits_in_both_crop_and_overlay() {
    let size = (960, 540);
    let point = (854, 486);
    let expected_crop = compute_focus_crop(size, point, None);
    let render = |control| {
        let mut bytes = [80, 90, 100, 255].repeat(960 * 540);
        render_step_overlay(&mut bytes, size, 42, point, control);
        bytes
    };
    let expected = render(None);
    for (name, x, y, width, height) in [
        ("window", 0, 0, 960, 540),
        ("panel", 560, 300, 385, 230),
        ("stale", 20, 60, 150, 44),
        ("overflowing", 820, 460, u32::MAX, 80),
    ] {
        let control = Some(SopRect {
            x,
            y,
            width,
            height,
        });
        assert_eq!(
            compute_focus_crop(size, point, control),
            expected_crop,
            "{name}"
        );
        assert!(render(control) == expected, "{name}");
        let mut doc = SopDocument::new("Guide");
        doc.push(
            "Step",
            "",
            "step.png",
            size,
            point,
            control,
            StepCropMode::Focus,
        );
        assert_eq!(doc.steps[0].control_box, None, "{name}: raw hit retained");
    }
}

#[test]
fn sop_focus_keeps_a_wide_button_wholly_in_the_crop_when_clicked_at_its_end() {
    let control = SopRect {
        x: 540,
        y: 416,
        width: 490,
        height: 40,
    };
    let point = (1029, 439);
    let crop = compute_focus_crop((1920, 1080), point, Some(control));
    assert!(crop.x < control.x && crop.right() > control.right());
    let local = SopRect {
        x: control.x - crop.x,
        y: control.y - crop.y,
        ..control
    };
    let point = (point.0 - crop.x, point.1 - crop.y);
    assert_eq!(
        focus_control((crop.width, crop.height), point, Some(local)),
        Some(local)
    );
}

#[test]
fn sop_overlay_preserves_clicked_icons_and_adds_contrast_on_both_backgrounds() {
    let accent = [0x38, 0xff, 0xd9, 0xff];
    let ink = [0x11, 0x0c, 0x09, 0xff];
    for (name, x, y, background) in [
        ("top left", 0, 0, [255; 4]),
        ("top right", 112, 0, [0, 0, 0, 255]),
        ("bottom left", 0, 80, [0, 0, 0, 255]),
        ("bottom right", 112, 80, [255; 4]),
        ("middle", 56, 40, [128, 128, 128, 255]),
    ] {
        let control = Some(SopRect {
            x,
            y,
            width: 16,
            height: 16,
        });
        let image = |number| {
            let mut pixels = background.repeat(128 * 96);
            render_step_overlay(&mut pixels, (128, 96), number, (x + 8, y + 8), control);
            pixels
        };
        let bytes = image(64);
        assert!(
            image(14) != bytes && image(61) != bytes,
            "both digits: {name}"
        );
        let pixel = |x: u32, y: u32| {
            let i = (y * 128 + x) as usize * 4;
            &bytes[i..i + 4]
        };
        for v in y + 2..y + 14 {
            for u in x + 2..x + 14 {
                assert_eq!(pixel(u, v), background, "{name}: {u},{v}");
            }
        }
        assert_eq!(pixel(x + 8, y), accent, "{name}");
        assert_eq!(pixel(x + 8, y + 1), ink, "{name}");
    }
}

#[test]
fn sop_overlay_corner_clicks_keep_a_rectangular_target_even_without_a_control() {
    let backdrop = [80, 90, 100, 255];
    for (x, y) in [(0, 0), (95, 0), (0, 95), (95, 95)] {
        let mut pixels = backdrop.repeat(96 * 96);
        render_step_overlay(&mut pixels, (96, 96), 1, (x, y), None);
        let pixel = |u: u32, v: u32| {
            let i = (v * 96 + u) as usize * 4;
            &pixels[i..i + 4]
        };
        assert_eq!(pixel(x, y), backdrop);
        assert_eq!(pixel(x.abs_diff(16), y), backdrop);
        assert_eq!(pixel(x.abs_diff(32), y), [0x38, 0xff, 0xd9, 0xff]);
        assert_eq!(
            pixel(x.abs_diff(22), y.abs_diff(16)),
            [0x38, 0xff, 0xd9, 0xff]
        );
        assert_eq!(pixel(x, y.abs_diff(16)), [0x38, 0xff, 0xd9, 0xff]);
    }
    let mut tiny = backdrop.repeat(3 * 3);
    let before = tiny.clone();
    render_step_overlay(&mut tiny, (1 << 31, 1 << 31), 64, (0, 0), None);
    assert_eq!(tiny, before);
    render_step_overlay(&mut tiny, (3, 3), 64, (0, 0), None);
    assert_eq!(&tiny[..4], backdrop);
}

#[test]
fn sop_serials_fit_inside_the_compact_long_image_badge() {
    for n in 1..=99 {
        let mut bytes = vec![0; 32 * 32 * 4];
        draw_bitmap_digits(&mut bytes, 32, 32, 16, 16, &n.to_string(), [255; 4]);
        assert!(bytes.contains(&255), "empty serial {n}");
        for (i, pixel) in bytes.chunks_exact(4).enumerate().filter(|(_, p)| p[0] != 0) {
            let (dx, dy) = ((i % 32) as i32 - 16, (i / 32) as i32 - 16);
            assert!(dx * dx + dy * dy <= 9 * 9, "{n} overflows at {dx},{dy}");
            assert_eq!(pixel, [255; 4]);
        }
    }
}
