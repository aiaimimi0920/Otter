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
