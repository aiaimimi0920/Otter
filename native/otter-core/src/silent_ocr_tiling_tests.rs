//! Unit tests for silent OCR gutter banding, padding, transparent cutout backing, and bisection.
use super::*;

fn paint_text_rows(width: u32, height: u32, row_pitch: u32, text_h: u32) -> Vec<u8> {
    let mut pixels = vec![248u8; (width * height * 4) as usize];
    for px in pixels.chunks_exact_mut(4) {
        px[3] = 255;
    }
    let mut y = 6u32;
    while y + text_h < height {
        for dy in 0..text_h {
            let row_off = ((y + dy) * width * 4) as usize;
            for x in (8..width.saturating_sub(8)).step_by(3) {
                let off = row_off + x as usize * 4;
                pixels[off..off + 4].copy_from_slice(&[20, 24, 32, 255]);
            }
        }
        y += row_pitch;
    }
    pixels
}

#[test]
fn small_opaque_region_uses_zero_copy_passthrough_while_thin_strip_pads_to_min_dim() {
    let normal = paint_text_rows(320, 160, 24, 12);
    let plan = Plan::build(320, 160, &normal).expect("valid normal plan");
    assert!(plan.is_passthrough());
    assert_eq!(
        plan.bands(),
        &[Band {
            top: 0,
            height: 160
        }]
    );

    let thin = paint_text_rows(600, 28, 24, 12);
    let thin_plan = Plan::build(600, 28, &thin).expect("valid thin plan");
    assert!(!thin_plan.is_passthrough());
    assert_eq!(thin_plan.bands().len(), 1);
    let (tw, th, tile) = thin_plan
        .materialize(&thin, thin_plan.bands()[0])
        .expect("padded tile");
    assert_eq!((tw, th), (600, MIN_TILE_DIM));
    assert!(tile.chunks_exact(4).all(|px| px[3] == 255));
}

#[test]
fn dense_4k_page_splits_at_inter_line_gutters_within_memory_and_attachment_budgets() {
    let (w, h) = (2560, 1440);
    let pixels = paint_text_rows(w, h, 20, 13);
    let plan = Plan::build(w, h, &pixels).expect("4K dense plan");
    assert!(!plan.is_passthrough());
    assert!(plan.bands().len() >= 20);
    for window in plan.bands().windows(2) {
        let cut = window[0].top + window[0].height;
        assert!(cut <= window[1].top);
        let phase = cut % 20;
        assert!(
            phase < 6 || phase >= 19,
            "cut y={cut} (phase={phase}) must land inside whitespace gutter, not mid-glyph"
        );
    }
    for &band in plan.bands() {
        assert!(u64::from(w) * u64::from(band.height) <= MAX_RAW_BAND_PIXELS);
        let (tw, th, _) = plan.materialize(&pixels, band).expect("band tile");
        assert!(tw >= MIN_TILE_DIM && th >= MIN_TILE_DIM);
    }
}

#[test]
fn sparse_tall_page_skips_blank_bands_and_coalesces_whitespace() {
    let (w, h) = (1200u32, 900u32);
    let mut pixels = vec![252u8; (w * h * 4) as usize];
    for px in pixels.chunks_exact_mut(4) {
        px[3] = 255;
    }
    // Only draw two compact paragraphs separated by 650 px of pure blank background.
    for &base_y in &[40u32, 740u32] {
        for dy in 0..14u32 {
            let row_off = ((base_y + dy) * w * 4) as usize;
            for x in (20..500u32).step_by(3) {
                let off = row_off + x as usize * 4;
                pixels[off..off + 4].copy_from_slice(&[15, 20, 30, 255]);
            }
        }
    }
    let plan = Plan::build(w, h, &pixels).expect("sparse tall plan");
    assert_eq!(
        plan.bands().len(),
        2,
        "pure blank middle band must be skipped"
    );
}

#[test]
fn transparent_boolean_cutouts_composite_onto_sampled_background_and_bisect_hits_gutter() {
    let (w, h) = (200, 120);
    let mut pixels = paint_text_rows(w, h, 24, 12);
    for y in 30..70u32 {
        for x in 40..120u32 {
            let off = ((y * w + x) * 4) as usize;
            pixels[off..off + 4].copy_from_slice(&[0, 0, 0, 0]);
        }
    }
    let plan = Plan::build(w, h, &pixels).expect("boolean masked plan");
    assert!(!plan.is_passthrough());
    let (tw, _, tile) = plan
        .materialize(&pixels, plan.bands()[0])
        .expect("composited tile");
    let hole_off = ((50 * tw + 80) * 4) as usize;
    assert_eq!(tile[hole_off..hole_off + 4], [248, 248, 248, 255]);

    let [top_half, bottom_half] = plan.bisect(Band { top: 0, height: h }).expect("bisect");
    assert_eq!(top_half.top, 0);
    assert_eq!(top_half.height + bottom_half.height, h);
    assert_eq!(bottom_half.top, top_half.height);
    assert!(plan.bisect(Band { top: 0, height: 32 }).is_none());
}

#[test]
fn invalid_dimensions_and_pure_blank_images_are_handled_safely() {
    assert!(Plan::build(0, 10, &[]).is_none());
    assert!(Plan::build(10, 10, &[0u8; 399]).is_none());

    let blank = vec![240u8; 1600 * 900 * 4];
    let plan = Plan::build(1600, 900, &blank).expect("blank large plan");
    assert_eq!(plan.bands().len(), 1);
}
