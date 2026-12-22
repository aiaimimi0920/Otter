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

    assert!(doc.merge_into_previous(1));
    assert_eq!(doc.steps.len(), MAX_SOP_STEPS - 1);
    assert!(doc.steps[0].note.contains("Step 1"));
    assert!(!doc.merge_into_previous(0));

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
