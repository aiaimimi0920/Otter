//! Bounded row intervals for transparent images. Expand one pixel to preserve linear-sampling edges, without alpha-threshold erosion of visible content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug)]
pub struct AlphaRegion {
    pub rectangles: Vec<Rect>,
    pub conservative: bool,
}

const MAX_RUNS: usize = 65_536;

pub fn build(width: u32, height: u32, pixels: &[u8]) -> Option<AlphaRegion> {
    build_layers(width, height, pixels, None)
}

/// source-over nontransparent regions are the union of both layers' alpha, without a complete composited-pixel copy.
pub fn build_layers(
    width: u32,
    height: u32,
    pixels: &[u8],
    annotations: Option<&[u8]>,
) -> Option<AlphaRegion> {
    build_layers_cancellable(
        width,
        height,
        pixels,
        annotations,
        crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
    )
}

/// Background restoration checks cancellation per row; cancelled results never enter fragmentation-fallback scans.
pub fn build_layers_cancellable(
    width: u32,
    height: u32,
    pixels: &[u8],
    annotations: Option<&[u8]>,
    cancelled: impl Fn() -> bool,
) -> Option<AlphaRegion> {
    if crate::viewport::checked_image_bytes(width, height) != Some(pixels.len())
        || annotations.is_some_and(|layer| layer.len() != pixels.len())
    {
        return None;
    }
    scan(width, height, pixels, annotations, MAX_RUNS, &cancelled)
}

// Only paid at the fragmentation limit. Expand the already dilated intervals
// into row bounds, not pixels. The current (partially scanned) row is excluded.
fn compact_completed_rows(exact: &[Rect], completed: u32) -> Vec<Rect> {
    let mut spans = vec![(u32::MAX, 0); completed as usize];
    for rect in exact {
        let end = rect.bottom.min(completed as i32) as usize;
        for (left, right) in &mut spans[rect.top as usize..end] {
            *left = (*left).min(rect.left as u32);
            *right = (*right).max(rect.right as u32);
        }
    }
    let mut compact = Vec::new();
    for (y, (left, right)) in spans.into_iter().enumerate() {
        if left < right {
            push_run(&mut compact, left, y as u32, right);
        }
    }
    compact
}

// A row is fully hittable even at alpha 1. Check only the alpha lanes;
// zero-valued RGB channels must not force a neighborhood scan.
fn covered(row: &[u8]) -> bool {
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    let row = {
        use std::arch::x86_64::*;
        let (blocks, tail) = row.as_chunks::<16>();
        for block in blocks {
            // SAFETY: SSE2 is a compile-time requirement and each unaligned
            // load is wholly inside a complete four-pixel block.
            unsafe {
                let p = _mm_loadu_si128(block.as_ptr().cast());
                if _mm_movemask_epi8(_mm_cmpeq_epi8(p, _mm_setzero_si128())) & 0x8888 != 0 {
                    return false;
                }
            }
        }
        tail
    };
    row.as_chunks::<4>().0.iter().all(|p| p[3] != 0)
}

fn scan(
    width: u32,
    height: u32,
    pixels: &[u8],
    annotations: Option<&[u8]>,
    limit: usize,
    cancelled: &impl Fn() -> bool,
) -> Option<AlphaRegion> {
    let w = width as usize;
    let stride = w * 4;
    let mut rectangles: Vec<Rect> = Vec::new();
    let mut coarse = false;
    // 3x3 dilation is separable: lazily cache three horizontally dilated bit rows; merge opaque rows directly without neighborhood reads.
    let mut rows = [Vec::<u8>::new(), Vec::<u8>::new(), Vec::<u8>::new()];
    let mut cached_y = [u32::MAX; 3];
    let mut raw = Vec::<u8>::new();
    for y in 0..height {
        if cancelled() {
            return None;
        }
        let row_pixels = &pixels[y as usize * stride..(y as usize + 1) * stride];
        if covered(row_pixels) {
            push_run(&mut rectangles, 0, y, width);
            continue;
        }
        for r in y.saturating_sub(1)..=(y + 1).min(height - 1) {
            let slot = (r % 3) as usize;
            if cached_y[slot] != r {
                fill_dilated_row(
                    w,
                    &pixels[r as usize * stride..(r as usize + 1) * stride],
                    annotations.map(|layer| &layer[r as usize * stride..(r as usize + 1) * stride]),
                    &mut raw,
                    &mut rows[slot],
                );
                cached_y[slot] = r;
            }
        }
        let s0 = (y.saturating_sub(1) % 3) as usize;
        let s1 = (y % 3) as usize;
        let s2 = ((y + 1).min(height - 1) % 3) as usize;
        let mut start = None;
        let mut first = None;
        let mut last = 0;
        for x in 0..w {
            let filled = (rows[s0][x] | rows[s1][x] | rows[s2][x]) != 0;
            let xu = x as u32;
            if filled {
                start.get_or_insert(xu);
                first.get_or_insert(xu);
                last = xu + 1;
            }
            if !coarse && (!filled || xu + 1 == width) {
                if let Some(left) = start.take() {
                    push_run(&mut rectangles, left, y, if filled { xu + 1 } else { xu });
                    if rectangles.len() > limit {
                        if cancelled() {
                            return None;
                        }
                        rectangles = compact_completed_rows(&rectangles, y);
                        coarse = true;
                    }
                }
            }
        }
        if coarse {
            if let Some(left) = first {
                push_run(&mut rectangles, left, y, last);
            }
        }
    }
    if cancelled() {
        None
    } else {
        Some(AlphaRegion {
            rectangles,
            conservative: coarse,
        })
    }
}

fn fill_dilated_row(
    width: usize,
    pixels: &[u8],
    annotations: Option<&[u8]>,
    raw: &mut Vec<u8>,
    out: &mut Vec<u8>,
) {
    raw.resize(width, 0);
    out.resize(width, 0);
    match annotations {
        Some(layer) => {
            for ((dst, p), a) in raw
                .iter_mut()
                .zip(pixels.chunks_exact(4))
                .zip(layer.chunks_exact(4))
            {
                *dst = u8::from((p[3] | a[3]) != 0);
            }
        }
        None => {
            for (dst, p) in raw.iter_mut().zip(pixels.chunks_exact(4)) {
                *dst = u8::from(p[3] != 0);
            }
        }
    }
    if width == 1 {
        out[0] = raw[0];
        return;
    }
    out[0] = raw[0] | raw[1];
    for x in 1..width - 1 {
        out[x] = raw[x - 1] | raw[x] | raw[x + 1];
    }
    out[width - 1] = raw[width - 2] | raw[width - 1];
}

fn push_run(rectangles: &mut Vec<Rect>, left: u32, y: u32, right: u32) {
    if let Some(last) = rectangles.last_mut() {
        if last.left == left as i32 && last.right == right as i32 && last.bottom == y as i32 {
            last.bottom += 1;
            return;
        }
    }
    rectangles.push(Rect {
        left: left as i32,
        top: y as i32,
        right: right as i32,
        bottom: y as i32 + 1,
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn coverage_checks_each_alpha_in_unaligned_rows_including_faint_tails() {
        for width in 1..=19 {
            let mut pixels = [0, 128, 0, 1].repeat(width + 1);
            let row = &mut pixels[4..];
            assert!(covered(row));
            for x in 0..width {
                row[x * 4 + 3] = 0;
                assert!(!covered(row), "width={width} x={x}");
                row[x * 4 + 3] = 255;
            }
            assert!(covered(row));
        }
    }

    #[test]
    fn cancellable_scan_matches_existing_mask_and_stops_between_rows() {
        let pixels = vec![255; 32 * 32 * 4];
        let actual = super::build_layers_cancellable(32, 32, &pixels, None, || false).unwrap();
        assert_eq!(
            actual.rectangles,
            [Rect {
                left: 0,
                top: 0,
                right: 32,
                bottom: 32,
            }]
        );
        assert!(!actual.conservative);
        let checks = std::cell::Cell::new(0);
        assert!(super::build_layers_cancellable(32, 32, &pixels, None, || {
            checks.set(checks.get() + 1);
            checks.get() >= 3
        })
        .is_none());
        assert!(
            checks.get() <= 4,
            "cancel must not trigger coarse fallback scan"
        );
        assert!(super::build_layers_cancellable(32, 32, &pixels, None, || true).is_none());
    }
    use super::*;
    #[test]
    fn raster_layer_alpha_survives_base_holes_without_composite_allocation() {
        let mut base = vec![0; 16 * 16 * 4];
        let mut annotations = base.clone();
        base[(3 * 16 + 3) * 4 + 3] = 128;
        annotations[(12 * 16 + 12) * 4 + 3] = 1;
        let union = build_layers(16, 16, &base, Some(&annotations)).unwrap();
        assert_eq!(
            union.rectangles,
            vec![
                Rect {
                    left: 2,
                    top: 2,
                    right: 5,
                    bottom: 5
                },
                Rect {
                    left: 11,
                    top: 11,
                    right: 14,
                    bottom: 14
                },
            ]
        );
        base.fill(0);
        assert_eq!(
            build_layers(16, 16, &base, Some(&annotations))
                .unwrap()
                .rectangles,
            build(16, 16, &annotations).unwrap().rectangles
        );
        annotations.fill(0);
        assert!(build_layers(16, 16, &base, Some(&annotations))
            .unwrap()
            .rectangles
            .is_empty());
        assert!(build_layers(16, 16, &base, Some(&[0; 4])).is_none());
    }
    #[test]
    fn solid_image_is_one_region_and_empty_image_is_empty() {
        assert_eq!(
            build(8, 8, &[255; 256]).unwrap().rectangles,
            vec![Rect {
                left: 0,
                top: 0,
                right: 8,
                bottom: 8
            }]
        );
        assert!(build(8, 8, &[0; 256]).unwrap().rectangles.is_empty());
        assert!(build(8, 8, &[0; 4]).is_none());
    }
    #[test]
    fn faint_pixel_retains_sampling_border_but_not_distant_transparency() {
        let mut pixels = vec![0; 12 * 12 * 4];
        pixels[(6 * 12 + 6) * 4 + 3] = 1;
        let region = build(12, 12, &pixels).unwrap();
        assert!(!region.conservative);
        assert_eq!(
            region.rectangles,
            vec![Rect {
                left: 5,
                top: 5,
                right: 8,
                bottom: 8
            }]
        );
    }

    #[test]
    fn fragmentation_keeps_completed_rows_and_finishes_the_current_row_once() {
        let (w, h) = (24, 12);
        let mut base = vec![0; w * h * 4];
        let mut overlay = base.clone();
        base[..w * 4].fill(255);
        for (x, y) in [(3, 4), (12, 4), (4, 9)] {
            base[(y * w + x) * 4 + 3] = 1;
        }
        overlay[(4 * w + 22) * 4 + 3] = 1;
        let expected = [
            Rect {
                left: 0,
                top: 0,
                right: 24,
                bottom: 2,
            },
            Rect {
                left: 2,
                top: 3,
                right: 24,
                bottom: 6,
            },
            Rect {
                left: 3,
                top: 8,
                right: 6,
                bottom: 11,
            },
        ];
        for limit in [1, 2, 4, 7] {
            let checks = std::cell::Cell::new(0);
            let mask = scan(w as u32, h as u32, &base, Some(&overlay), limit, &|| {
                checks.set(checks.get() + 1);
                false
            })
            .unwrap();
            assert!(mask.conservative);
            assert_eq!(mask.rectangles, expected, "limit={limit}");
            assert_eq!(
                checks.get(),
                h + 2,
                "one check per row plus transition and completion"
            );
        }
        let checks = std::cell::Cell::new(0);
        assert!(scan(w as u32, h as u32, &base, Some(&overlay), 2, &|| {
            checks.set(checks.get() + 1);
            checks.get() == 6
        })
        .is_none());
    }

    #[test]
    fn fragmented_alpha_has_a_bounded_conservative_fallback() {
        let mut pixels = vec![0; 1024 * 1024 * 4];
        for y in (2..1024).step_by(4) {
            for x in (2..1024).step_by(4) {
                pixels[(y * 1024 + x) * 4 + 3] = 255;
            }
        }
        let region = build(1024, 1024, &pixels).unwrap();
        assert!(region.conservative);
        // Every dotted row covers its full horizontal span plus one sampling pixel.
        // Consecutive spans leave one empty row between them, even in coarse mode.
        let expected: Vec<_> = (2..1024)
            .step_by(4)
            .map(|y| Rect {
                left: 1,
                top: y - 1,
                right: 1024,
                bottom: y + 2,
            })
            .collect();
        assert_eq!(region.rectangles, expected);
    }
}
