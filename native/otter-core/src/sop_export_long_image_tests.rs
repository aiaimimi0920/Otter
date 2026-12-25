use super::*;
use crate::wave3_prefs::StepCropMode;

#[test]
fn sop_long_image_composes_deterministic_cards_and_rejects_empty_or_oversized() {
    let empty_doc = SopDocument::new("Empty");
    assert_eq!(
        compose_long_image(&empty_doc, &[]).unwrap_err(),
        SopExportError::Empty
    );

    let mut doc = SopDocument::new("Demo");
    doc.push(
        "One",
        "",
        "a.png",
        (320, 180),
        (20, 20),
        None,
        StepCropMode::Focus,
    );
    doc.push(
        "Two",
        "",
        "b.png",
        (400, 120),
        (50, 50),
        None,
        StepCropMode::Full,
    );

    let s1 = [10u8, 200, 40, 255].repeat(320 * 180);
    let s2 = [220u8, 80, 10, 255].repeat(400 * 120);
    let (w, h, px, plan) = compose_long_image(&doc, &[(320, 180, &s1), (400, 120, &s2)]).unwrap();
    assert!(w >= MIN_CANVAS_W);
    assert_eq!(plan.cards.len(), 2);
    assert!(h > 180 + 120 + BANNER_H);
    assert_eq!(px.len(), (w as usize) * (h as usize) * 4);

    // Check embedded pixel fidelity in both cards.
    let c0 = plan.cards[0];
    let p0 = ((c0.img_y as usize + 10) * w as usize + c0.img_x as usize + 10) * 4;
    assert_eq!(&px[p0..p0 + 4], &[10, 200, 40, 255]);
    let c1 = plan.cards[1];
    let p1 = ((c1.img_y as usize + 10) * w as usize + c1.img_x as usize + 10) * 4;
    assert_eq!(&px[p1..p1 + 4], &[220, 80, 10, 255]);

    // Reject oversized height cleanly without OOM.
    assert_eq!(
        plan_long_image(&[(100, 10_000), (100, 10_000)]).unwrap_err(),
        SopExportError::Budget
    );
}

#[test]
fn sop_fit_reserves_multiline_headers_and_all_64_steps_before_rasterization() {
    let original = [(560, 340); MAX_SOP_STEPS];
    assert_eq!(plan_long_image(&original), Err(SopExportError::Budget));
    let mut headers = [78; MAX_SOP_STEPS + 1];
    headers[0] = 104;
    let fit = fit_step_sizes(&original, &headers).unwrap();
    assert_eq!(fit.len(), 64);
    let mut order = Vec::new();
    let (w, h, buf, plan) = compose_streamed_at_width(
        &fit,
        &headers,
        &[],
        640,
        SCREEN,
        |i| {
            order.push(i);
            let (w, h) = fit[i];
            Ok([i as u8, 11, 33, 255].repeat((w * h) as usize))
        },
        |_, _| Ok(()),
    )
    .unwrap();
    assert_eq!(order, (0..64).collect::<Vec<_>>());
    assert_eq!(plan.cards.len(), 64);
    assert_eq!(w, 640, "must retain measured text width");
    assert!(
        (MAX_DIMENSION - 63..=MAX_DIMENSION).contains(&h),
        "fit left too much unused height: {h}"
    );
    let mut top = OUTER_PAD + headers[0];
    for (i, card) in plan.cards.iter().enumerate() {
        assert_eq!(card.y, top);
        assert_eq!(card.img_y, top + headers[i + 1]);
        assert!(card.img_h > 120 && (card.img_w * 340).abs_diff(card.img_h * 560) <= 170);
        let offset = ((card.img_y * w + card.img_x) * 4) as usize;
        assert_eq!(&buf[offset..offset + 4], &[i as u8, 11, 33, 255]);
        top = card.img_y + card.img_h + CARD_PAD + CARD_GAP;
    }
    assert_eq!(top - CARD_GAP + OUTER_PAD, h);
}

#[test]
fn sop_fit_preserves_small_frames_limits_large_ones_and_rejects_impossible_captions() {
    let fit = fit_step_sizes(&[(96, 64), (4096, 2048), (80, 1)], &[]).unwrap();
    assert_eq!(fit, [(96, 64), (2048, 1024), (80, 1)]);
    assert_eq!(
        fit_step_sizes(&[(1, 1)], &[52, u32::MAX]),
        Err(SopExportError::Budget)
    );
    assert_eq!(
        fit_step_sizes(&[(1, 1)], &[52]),
        Err(SopExportError::Geometry)
    );
    assert_eq!(
        fit_step_sizes(&[(0, 80)], &[]),
        Err(SopExportError::Geometry)
    );
    assert_eq!(
        fit_step_sizes(&[(1, 1); 65], &[]),
        Err(SopExportError::Geometry)
    );
    assert_eq!(
        plan_long_image(&[(8000, 10_000)]),
        Err(SopExportError::Budget),
        "both axes legal but byte count exceeds encoder"
    );
}
