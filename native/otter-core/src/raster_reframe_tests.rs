//! Unit tests for `raster_reframe`: simultaneous inward crop + outward expansion,
//! four-edge independent mode-bucket sampling, deterministic corner priority, and scaled preview.
use super::*;
use crate::{crop_geometry::Rect, raster_strip::PreviewOp};

fn make_bordered_image(w: u32, h: u32) -> Pixels {
    let mut data = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let color = if y < 2 {
                [10, 20, 30, 255] // top 2px: dark header
            } else if y >= h - 2 {
                [40, 50, 60, 255] // bottom 2px: footer
            } else if x < 2 {
                [70, 80, 90, 255] // left 2px: sidebar
            } else if x >= w - 2 {
                [210, 220, 230, 255] // right 2px: light right margin
            } else {
                [(x % 200) as u8, (y % 200) as u8, 150, 255]
            };
            let off = ((y * w + x) * 4) as usize;
            data[off..off + 4].copy_from_slice(&color);
        }
    }
    data.into()
}

#[test]
fn mixed_inward_crop_and_outward_expand_preserves_intersection_and_fills_sampled_edges() {
    let size = (100, 80);
    let src = make_bordered_image(size.0, size.1);
    // Crop left 20, crop bottom 10, expand top 10, expand right 30 -> output 110 x 80
    let rect = IntRect {
        left: 20,
        top: -10,
        right: 130,
        bottom: 70,
    };
    assert!(!rect.is_pure_inward(size));
    assert!(rect.has_outward_expansion(size));
    assert_eq!(rect.dimensions(), Some((110, 80)));

    let colors = EdgeColors::sample_direct(&src, size, rect);
    assert_eq!(colors.top, [10, 20, 30, 255]);
    assert_eq!(colors.right, [210, 220, 230, 255]);
    assert_eq!(colors.left, [0, 0, 0, 0]);
    assert_eq!(colors.bottom, [0, 0, 0, 0]);

    let (out_sz, out) = reframe(&src, size, rect, colors, || false).unwrap();
    assert_eq!(out_sz, (110, 80));

    let px_at = |buf: &[u8], w: u32, x: u32, y: u32| -> [u8; 4] {
        let off = ((y * w + x) * 4) as usize;
        buf[off..off + 4].try_into().unwrap()
    };

    // Top band [0..10) spans full width [0..110), including top-right corner [80..110, 0..10)
    for y in 0..10 {
        for x in [0, 50, 79, 80, 109] {
            assert_eq!(px_at(&out, 110, x, y), [10, 20, 30, 255], "top ({x},{y})");
        }
    }
    // Middle rows [10..80) correspond to source y in [0..70):
    // [0..80) copies source x in [20..100); [80..110) fills right edge color!
    for dy in 10..80 {
        let sy = dy - 10;
        for dx in 0..80 {
            let sx = dx + 20;
            assert_eq!(
                px_at(&out, 110, dx, dy),
                px_at(&src, 100, sx, sy),
                "intersection ({dx},{dy})"
            );
        }
        for dx in 80..110 {
            assert_eq!(
                px_at(&out, 110, dx, dy),
                [210, 220, 230, 255],
                "right band ({dx},{dy})"
            );
        }
    }
}

#[test]
fn four_way_expansion_honors_top_bottom_priority_solid_transparent_and_limits() {
    let size = (20, 16);
    let src = make_bordered_image(size.0, size.1);
    let rect = IntRect {
        left: -6,
        top: -4,
        right: 28,
        bottom: 22,
    };
    let colors = EdgeColors::sample_direct(&src, size, rect);
    let (out_sz, out) = reframe(&src, size, rect, colors, || false).unwrap();
    assert_eq!(out_sz, (34, 26));
    // Top-left corner (0,0) gets top color; bottom-right corner (33,25) gets bottom color; middle-left (0,10) gets left color
    assert_eq!(&out[0..4], &[10, 20, 30, 255]);
    let br = ((25 * 34 + 33) * 4) as usize;
    assert_eq!(&out[br..br + 4], &[40, 50, 60, 255]);
    let ml = ((10 * 34) * 4) as usize;
    assert_eq!(&out[ml..ml + 4], &[70, 80, 90, 255]);

    // Transparent fill leaves outward regions [0, 0, 0, 0] and preview composites 8px checkerboard
    let (_, trans) = reframe(&src, size, rect, EdgeColors::uniform([0; 4]), || false).unwrap();
    assert_eq!(&trans[0..4], &[0, 0, 0, 0]);
    let view = StripView::new(
        Rect {
            x: 0.0,
            y: 0.0,
            width: 20.0,
            height: 16.0,
        },
        size,
        None,
    )
    .unwrap();
    let mut preview = vec![0u8; 34 * 26 * 4];
    crate::raster_strip::render_preview_into(
        (&src, size),
        None,
        view,
        PreviewOp::Reframe {
            rect,
            colors: EdgeColors::uniform([0; 4]),
        },
        &mut preview,
        (34, 26),
    );
    // Interior checkerboard pixel (1,1) is opaque light/dark checker, not raw zero alpha
    assert_eq!(preview[(34 + 1) * 4 + 3], 255);

    // Validation & cancellation guards
    assert_eq!(
        reframe(&src, size, IntRect::full((3, 10)), colors, || false),
        Err(StripError::TooSmall)
    );
    assert_eq!(
        reframe(
            &src,
            size,
            IntRect {
                left: 0,
                top: 0,
                right: 16385,
                bottom: 10
            },
            colors,
            || false,
        ),
        Err(StripError::DimensionLimit)
    );
    assert_eq!(
        reframe(&src, size, rect, colors, || true),
        Err(StripError::Cancelled)
    );
}

#[test]
fn extreme_i32_min_offsets_premultiplied_guard_and_strided_independent_annotations() {
    let size = (8, 8);
    let src = make_bordered_image(8, 8);
    // Non-premultiplied BGRA (B > A) must be rejected cleanly with InvalidInput.
    assert_eq!(
        reframe(
            &src,
            size,
            IntRect::full(size),
            EdgeColors::uniform([200, 0, 0, 100]),
            || false,
        ),
        Err(StripError::InvalidInput)
    );

    // Extreme `i32::MIN` left/top coordinates must never overflow signed negation or subtraction.
    let extreme = IntRect {
        left: i32::MIN,
        top: i32::MIN,
        right: i32::MIN + 6,
        bottom: i32::MIN + 6,
    };
    let colors = EdgeColors {
        left: [12, 34, 56, 255],
        top: [90, 80, 70, 255],
        right: [1, 2, 3, 255],
        bottom: [4, 5, 6, 255],
    };
    let (ext_sz, ext_px) = reframe(&src, size, extreme, colors, || false).unwrap();
    assert_eq!(ext_sz, (6, 6));
    assert_eq!(&ext_px[0..4], &[90, 80, 70, 255]);

    // Strided preview (`dst_stride > dw * 4`) must write exact row pitches and blend annotations
    // even when base projection lies outside base bounds.
    let vis = StripView::new(
        Rect {
            x: 0.0,
            y: 0.0,
            width: 8.0,
            height: 8.0,
        },
        size,
        Some(crate::image_projection::Projection {
            source: Rect {
                x: 100.0,
                y: 100.0,
                width: 8.0,
                height: 8.0,
            },
            target: Rect {
                x: 0.0,
                y: 0.0,
                width: 8.0,
                height: 8.0,
            },
        }),
    )
    .unwrap();
    let ann = [0, 200, 0, 255].repeat(64);
    let stride = 20 * 4;
    let mut strided = vec![0xEEu8; stride * 8];
    crate::raster_strip::render_preview_strided(
        (&src, size),
        Some((&ann, size)),
        vis,
        PreviewOp::Reframe {
            rect: IntRect {
                left: -2,
                top: 0,
                right: 8,
                bottom: 8,
            },
            colors,
        },
        &mut strided,
        stride,
        (10, 8),
    );
    // Outward left pixel (dx=1, dy=4) gets colors.left; in-frame pixel (dx=5, dy=4) blends green annotation;
    // padding bytes beyond dw*4 remain untouched 0xEE!
    assert_eq!(&strided[4 * stride + 4..4 * stride + 8], &[12, 34, 56, 255]);
    assert_eq!(
        &strided[4 * stride + 20..4 * stride + 24],
        &[0, 200, 0, 255]
    );
    assert_eq!(strided[4 * stride + 10 * 4], 0xEE);
}
