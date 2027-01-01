//! Boolean-region mask delivery and alpha hit-region round-trip regression.
use crate::desktop::capture_boolean_mask_delivery::{apply_mask_to_outcome, effective_mode};
use otter_core::capture_boolean_region::{BooleanOp, BooleanRegion, GapFill, Step};

#[test]
fn masked_boolean_pin_hit_region_passes_through_hole_and_gap_and_routes_sdr() {
    let mut region = BooleanRegion::new([200, 100]);
    for (op, rect) in [
        (BooleanOp::Union, [0, 0, 80, 40]),
        (BooleanOp::Subtract, [20, 10, 40, 30]),
        (BooleanOp::Union, [100, 0, 140, 40]),
    ] {
        region.push_step(Step { op, rect });
    }
    let eval = region.evaluate(None);
    assert_eq!(
        effective_mode(
            crate::capture_dynamic::Mode::Auto,
            Some(&(eval.clone(), GapFill::Transparent)),
        ),
        crate::capture_dynamic::Mode::Sdr
    );
    assert_eq!(
        effective_mode(crate::capture_dynamic::Mode::Auto, None),
        crate::capture_dynamic::Mode::Auto
    );

    let mut pixels = vec![42u8; 140 * 40 * 4];
    pixels.chunks_exact_mut(4).for_each(|px| px[3] = 255);
    let outcome = crate::capture_dynamic::Outcome {
        backend: crate::capture_dynamic::Backend::Gdi,
        frame: crate::capture_dynamic::Frame::Sdr(crate::capture_color::SdrFrame {
            width: 140,
            height: 40,
            pixels: pixels.into(),
        }),
        reason: None,
        downgraded: false,
        display: None,
        diagnostic: None,
    };
    let masked =
        apply_mask_to_outcome(outcome, &(eval, GapFill::Transparent), &Default::default()).unwrap();
    let crate::capture_dynamic::Frame::Sdr(frame) = masked.frame else {
        unreachable!()
    };
    let image = crate::desktop::image::Image {
        width: frame.width,
        height: frame.height,
        pixels: frame.pixels,
    };

    let _hit = crate::desktop::hit_region::HitRegion::prepare(&image).unwrap();
    let hits = |mask: &crate::alpha_region::AlphaRegion, x: i32, y: i32| {
        mask.rectangles
            .iter()
            .any(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
    };
    let mask = crate::alpha_region::build(image.width, image.height, &image.pixels).unwrap();
    assert!(hits(&mask, 10, 20) && hits(&mask, 120, 20));
    assert!(!hits(&mask, 30, 20) && !hits(&mask, 90, 20));

    let mut ann = vec![0u8; 140 * 40 * 4];
    ann[(20 * 140 + 30) * 4 + 3] = 255;
    ann[(20 * 140 + 90) * 4 + 3] = 255;
    let layered =
        crate::alpha_region::build_layers(image.width, image.height, &image.pixels, Some(&ann))
            .unwrap();
    assert!(hits(&layered, 30, 20) && hits(&layered, 90, 20));
}
