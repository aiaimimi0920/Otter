//! Unit tests for raster_strip cut/insert precision, full-cut clamping, budget leases, and scaled preview.
use super::*;
use crate::byte_budget::Budget;
use crate::{
    crop_geometry::Rect,
    raster_strip_sample::{sample_edge_color, StripView},
};

fn view(size: (u32, u32)) -> StripView {
    StripView::new(
        Rect {
            x: 0.0,
            y: 0.0,
            width: size.0 as f64,
            height: size.1 as f64,
        },
        size,
        None,
    )
    .unwrap()
}

#[test]
fn mode_bucket_rejects_black_text_noise_and_recovers_exact_background() {
    let bg = [0xFB, 0xF7, 0xF4, 0xFF];
    let pixels: Vec<u8> = (0..800)
        .flat_map(|i| if i % 100 < 35 { [0, 0, 0, 255] } else { bg })
        .collect();
    for split in [0, 4, 8] {
        assert_eq!(
            sample_edge_color(&pixels, (100, 8), Axis::Horizontal, split),
            bg
        );
    }
}

#[test]
fn vertical_sampling_and_transparent_majority_follow_contract() {
    let bg = [0xEE, 0xF0, 0xF2, 0xFF];
    let pixels: Vec<u8> = (0..120)
        .flat_map(|i| if i / 6 < 6 { [16, 16, 16, 255] } else { bg })
        .collect();
    assert_eq!(sample_edge_color(&pixels, (6, 20), Axis::Vertical, 3), bg);
    let pixels: Vec<u8> = (0..40)
        .flat_map(|i| if i % 10 < 6 { [0, 0, 0, 16] } else { [255; 4] })
        .collect();
    assert_eq!(
        sample_edge_color(&pixels, (10, 4), Axis::Horizontal, 2),
        [0; 4]
    );
}

fn striped_image(w: u32, h: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            buf.extend_from_slice(&[x as u8, y as u8, ((x + y) & 0xff) as u8, 255]);
        }
    }
    buf
}

fn pixel_at(buf: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let off = (y as usize * w as usize + x as usize) * 4;
    [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]
}

#[test]
fn horizontal_cut_head_middle_tail_and_full_clamp_match_exact_bytes() {
    let src = striped_image(6, 10);
    // Head cut [0..3) -> remaining rows 3..10 (height 7)
    let ((w, h), out) = cut_strip(&src, (6, 10), Axis::Horizontal, 0, 3, false, || false).unwrap();
    assert_eq!((w, h), (6, 7));
    assert_eq!(pixel_at(&out, w, 2, 0), [2, 3, 5, 255]);
    assert_eq!(pixel_at(&out, w, 5, 6), [5, 9, 14, 255]);

    // Middle cut [2..6) -> remaining rows 0,1,6,7,8,9 (height 6)
    let ((w, h), out) = cut_strip(&src, (6, 10), Axis::Horizontal, 2, 6, false, || false).unwrap();
    assert_eq!((w, h), (6, 6));
    assert_eq!(pixel_at(&out, w, 1, 1), [1, 1, 2, 255]);
    assert_eq!(pixel_at(&out, w, 1, 2), [1, 6, 7, 255]);

    // Tail cut [7..10) -> remaining rows 0..7 (height 7)
    let ((w, h), out) = cut_strip(&src, (6, 10), Axis::Horizontal, 7, 10, false, || false).unwrap();
    assert_eq!((w, h), (6, 7));
    assert_eq!(pixel_at(&out, w, 4, 6), [4, 6, 10, 255]);

    // Full-image cut [0..10) clamps to retain at least 1 px row (row 9).
    let ((w, h), out) = cut_strip(&src, (6, 10), Axis::Horizontal, 0, 10, false, || false).unwrap();
    assert_eq!((w, h), (6, 1));
    assert_eq!(pixel_at(&out, w, 3, 0), [3, 9, 12, 255]);

    // Micro-jitter (< 2 px) is rejected cleanly.
    assert_eq!(
        cut_strip(&src, (6, 10), Axis::Horizontal, 4, 5, false, || false).unwrap_err(),
        StripError::TooSmall
    );
}

#[test]
fn vertical_cut_with_seam_hint_and_insert_match_exact_bytes() {
    let src = striped_image(10, 4);
    let ((w, h), cut) = cut_strip(&src, (10, 4), Axis::Vertical, 3, 7, true, || false).unwrap();
    assert_eq!((w, h), (6, 4));
    assert_eq!(pixel_at(&cut, w, 2, 1), [2, 1, 3, 255]);
    // Column 3 is the seam join; row 0 falls in the dash phase (0 % 10 < 6) so it differs subtly from raw [7, 0, 7, 255].
    assert_ne!(pixel_at(&cut, w, 3, 0), [7, 0, 7, 255]);
    assert_eq!(pixel_at(&cut, w, 4, 1), [8, 1, 9, 255]);

    let fill = [10, 20, 30, 255];
    let ((w, h), ins) = insert_strip(&src, (10, 4), Axis::Vertical, 4, 3, fill, || false).unwrap();
    assert_eq!((w, h), (13, 4));
    assert_eq!(pixel_at(&ins, w, 3, 2), [3, 2, 5, 255]);
    assert_eq!(pixel_at(&ins, w, 4, 2), fill);
    assert_eq!(pixel_at(&ins, w, 6, 2), fill);
    assert_eq!(pixel_at(&ins, w, 7, 2), [4, 2, 6, 255]);
}

#[test]
fn horizontal_insert_head_tail_dimension_limit_and_budget_release_cleanly() {
    let src = striped_image(4, 4);
    let fill = [0xAA, 0xBB, 0xCC, 0xFF];
    // Head insert at split=0
    let ((w, h), ins) = insert_strip(&src, (4, 4), Axis::Horizontal, 0, 2, fill, || false).unwrap();
    assert_eq!((w, h), (4, 6));
    assert_eq!(pixel_at(&ins, w, 1, 0), fill);
    assert_eq!(pixel_at(&ins, w, 1, 2), [1, 0, 1, 255]);
    // Tail insert at split=4
    let ((w, h), ins) = insert_strip(&src, (4, 4), Axis::Horizontal, 4, 2, fill, || false).unwrap();
    assert_eq!((w, h), (4, 6));
    assert_eq!(pixel_at(&ins, w, 2, 3), [2, 3, 5, 255]);
    assert_eq!(pixel_at(&ins, w, 2, 5), fill);

    // Exceeding 16384 edge limit fails cleanly.
    assert_eq!(
        insert_strip(&src, (4, 4), Axis::Horizontal, 2, 16381, fill, || false).unwrap_err(),
        StripError::DimensionLimit
    );

    // Tight byte_budget fails gracefully and returns used() to 0.
    let budget = Budget::new(16);
    let err = insert_strip_with(
        &src,
        (4, 4),
        Axis::Horizontal,
        2,
        4,
        fill,
        |n| budget.reserve(n),
        || false,
    )
    .unwrap_err();
    assert_eq!(err, StripError::BudgetExceeded);
    assert_eq!(budget.used(), 0);
}

#[test]
fn scaled_preview_renders_two_slice_cut_and_checkerboard_transparent_insert() {
    let src = striped_image(8, 8);
    let vis = view((8, 8));
    let mut dst = vec![0u8; 8 * 12 * 4];
    render_preview_into(
        (&src, (8, 8)),
        None,
        vis,
        PreviewOp::Insert {
            axis: Axis::Horizontal,
            split: 4,
            delta: 4,
            fill: [0, 0, 0, 0],
        },
        &mut dst,
        (8, 12),
    );
    // Interior of transparent inserted strip (x=2, y=5) shows 8px checkerboard light tile [208, 208, 208, 255].
    assert_eq!(pixel_at(&dst, 8, 2, 5), [208, 208, 208, 255]);
    // Interior below inserted strip maps back to row 4 of original image.
    assert_eq!(pixel_at(&dst, 8, 2, 8), [2, 4, 6, 255]);
}

#[test]
fn preview_cut_axes_alpha_checker_tiles_and_single_pixel_border_are_exact() {
    let src = striped_image(32, 32);
    for axis in [Axis::Horizontal, Axis::Vertical] {
        let mut dst = vec![0; 8 * 8 * 4];
        render_preview_into(
            (&src, (32, 32)),
            None,
            view((32, 32)),
            PreviewOp::Cut {
                axis,
                start: 8,
                end: 24,
                seam_hint: false,
            },
            &mut dst,
            (8, 8),
        );
        let (x, y) = if axis == Axis::Horizontal {
            (16, 24)
        } else {
            (24, 16)
        };
        assert_eq!(
            pixel_at(&dst, 8, 4, 4),
            pixel_at(&src, 32, x, y),
            "{axis:?}"
        );
    }
    let base = [20, 40, 60, 128].repeat(24 * 16);
    let ann = [40, 20, 10, 128].repeat(24 * 16);
    let mut dst = vec![0; base.len()];
    render_preview_into(
        (&base, (24, 16)),
        Some((&ann, (24, 16))),
        view((24, 16)),
        PreviewOp::Rect(SubRect {
            x: 0,
            y: 0,
            width: 24,
            height: 16,
        }),
        &mut dst,
        (24, 16),
    );
    // Source-over yields [50,40,40,192]; the remaining 63/255 covers the checker.
    assert_eq!(pixel_at(&dst, 24, 2, 2), [101, 91, 91, 255]);
    assert_eq!(pixel_at(&dst, 24, 10, 2), [92, 82, 82, 255]);
    assert_eq!(pixel_at(&dst, 24, 0, 2), [138, 130, 130, 255]);
    assert_eq!(pixel_at(&dst, 24, 1, 2), [101, 91, 91, 255]);
}

#[test]
fn fractional_view_sampler_matches_authoritative_projection_and_cancel_releases_lease() {
    let src: crate::pixels::Pixels = striped_image(16, 8).into();
    let frame = Rect {
        x: 2.25,
        y: 0.5,
        width: 4.5,
        height: 3.25,
    };
    let mapping = crate::image_projection::Projection {
        source: view((16, 8)).frame,
        target: view((8, 4)).frame,
    };
    let vis = StripView::new(frame, (16, 8), Some(mapping)).unwrap();
    let reference =
        crate::raster_projection::project_region(&src, (16, 8), vis.size, vis.base, || false)
            .unwrap();
    for y in 0..vis.size.1 {
        for x in 0..vis.size.0 {
            assert_eq!(
                vis.base_pixel(&src, (16, 8), x, y),
                pixel_at(&reference, vis.size.0, x, y)
            );
        }
    }
    let budget = Budget::new(4096);
    let calls = std::cell::Cell::new(0);
    let error = insert_strip_with(
        &src,
        (16, 8),
        Axis::Horizontal,
        2,
        4,
        [0; 4],
        |n| budget.reserve(n),
        || {
            calls.set(calls.get() + 1);
            calls.get() > 1
        },
    )
    .unwrap_err();
    assert_eq!(error, StripError::Cancelled);
    assert_eq!(budget.used(), 0);
}
