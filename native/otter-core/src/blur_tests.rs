use super::*;

#[test]
fn fractional_kernel_matches_independent_impulse_reference() {
    let mut bytes = vec![0; 17 * 17 * 4];
    bytes[(8 * 17 + 8) * 4..(8 * 17 + 8) * 4 + 4].fill(255);
    let source: Pixels = bytes.into();
    let area = Region {
        x: 0,
        y: 0,
        width: 17,
        height: 17,
    };
    let sigma = 1.4f64;
    let radius = (3.0 * sigma).ceil() as i32;
    let weight = |x: i32| (-(x as f64).powi(2) / (2.0 * sigma * sigma)).exp();
    let total: f64 = (-radius..=radius).map(weight).sum();
    let result = region_precise(&source, (17, 17), area, sigma as f32, || false).unwrap();
    for y in -radius..=radius {
        for x in -radius..=radius {
            let expected = (255.0 * weight(x) * weight(y) / (total * total)).round() as u8;
            let index = (((8 + y) * 17 + 8 + x) * 4) as usize;
            assert_eq!(result[index], expected);
        }
    }
    let rounded = region(&source, (17, 17), area, 1, || false).unwrap();
    assert_ne!(&result[..], &rounded[..]);
    for sigma in [f32::NAN, f32::INFINITY, 0.5, 65.0] {
        assert!(matches!(
            region_precise(&source, (17, 17), area, sigma, || false),
            Err(BlurError::InvalidInput)
        ));
    }
}

#[test]
fn rolling_rows_match_independent_single_row_evaluation_after_wraparound() {
    let source: Pixels = (0..17 * 80)
        .flat_map(|i| {
            let alpha = (i % 256) as u8;
            [alpha / 3, alpha / 2, alpha, alpha]
        })
        .collect::<Vec<_>>()
        .into();
    let area = Region {
        x: 3,
        y: 7,
        width: 9,
        height: 60,
    };
    for sigma in [1, 3, 16, 64] {
        let full = region(&source, (17, 80), area, sigma, || false).unwrap();
        for row in [0, 1, 7, 13, 31, 59] {
            let independent = region(
                &source,
                (17, 80),
                Region {
                    y: area.y + row,
                    height: 1,
                    ..area
                },
                sigma,
                || false,
            )
            .unwrap();
            let start = row as usize * 9 * 4;
            assert_eq!(
                &full[start..start + 36],
                &independent[..],
                "sigma={sigma} row={row}"
            );
        }
    }
}

#[test]
fn impulse_spreads_symmetrically_and_preserves_premultiplied_channels() {
    let mut bytes = vec![0; 15 * 15 * 4];
    bytes[(7 * 15 + 7) * 4..(7 * 15 + 7) * 4 + 4].copy_from_slice(&[32, 64, 128, 128]);
    let source: Pixels = bytes.into();
    let result = region(
        &source,
        (15, 15),
        Region {
            x: 0,
            y: 0,
            width: 15,
            height: 15,
        },
        1,
        || false,
    )
    .unwrap();
    let alpha = |x: usize, y: usize| result[(y * 15 + x) * 4 + 3];
    assert!(alpha(7, 7) > alpha(6, 7) && alpha(6, 7) > 0);
    assert_eq!(alpha(6, 7), alpha(8, 7));
    assert_eq!(alpha(7, 6), alpha(7, 8));
    assert!(result
        .chunks_exact(4)
        .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]));
    assert_eq!(source[(7 * 15 + 7) * 4 + 3], 128);
}

#[test]
fn region_uses_source_halo_and_matches_full_frame_crop() {
    let source: Pixels = (0..32 * 20)
        .flat_map(|i| [(i % 200) as u8, 40, 80, 255])
        .collect::<Vec<_>>()
        .into();
    let full = region(
        &source,
        (32, 20),
        Region {
            x: 0,
            y: 0,
            width: 32,
            height: 20,
        },
        3,
        || false,
    )
    .unwrap();
    let part = region(
        &source,
        (32, 20),
        Region {
            x: 7,
            y: 5,
            width: 13,
            height: 9,
        },
        3,
        || false,
    )
    .unwrap();
    for y in 0..9 {
        assert_eq!(
            &part[y * 13 * 4..(y + 1) * 13 * 4],
            &full[((y + 5) * 32 + 7) * 4..((y + 5) * 32 + 20) * 4]
        );
    }
    assert!(full[3] < 255); // Outside images is transparent, not infinitely replicated edge pixels.
}

#[test]
fn tiled_channels_match_single_pixel_tails_at_strip_boundaries() {
    let size = (41, 13);
    let source: Pixels = (0..size.0 * size.1)
        .flat_map(|i| {
            let a = (i * 29) as u8;
            [a / 5, a / 2, a.saturating_sub(17), a]
        })
        .collect::<Vec<_>>()
        .into();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let render = |x, width| {
        region_scaled(
            &source,
            size,
            Region {
                x,
                y: 4,
                width,
                height: 1,
            },
            1.5,
            (1.25, 0.75),
            cancel_check(&stop),
        )
        .unwrap()
    };
    let expected: Vec<_> = (0..size.0).flat_map(|x| render(x, 1).to_vec()).collect();
    for width in [3, 4, 5, 15, 16, 17, 32, 41] {
        assert_eq!(
            &render(0, width)[..],
            &expected[..width as usize * 4],
            "width={width}"
        );
    }
}

#[test]
fn cancellation_and_invalid_regions_do_not_modify_source() {
    let source: Pixels = vec![255; 16 * 16 * 4].into();
    let area = Region {
        x: 0,
        y: 0,
        width: 16,
        height: 16,
    };
    assert_eq!(
        region(&source, (16, 16), area, 0, || false),
        Err(BlurError::InvalidInput)
    );
    assert_eq!(
        region(
            &source,
            (16, 16),
            Region {
                x: u32::MAX,
                ..area
            },
            1,
            || false
        ),
        Err(BlurError::InvalidInput)
    );
    let calls = std::cell::Cell::new(0);
    assert_eq!(
        region(&source, (16, 16), area, 2, || {
            calls.set(calls.get() + 1);
            calls.get() > 4
        }),
        Err(BlurError::Cancelled)
    );
    assert!(source.iter().all(|b| *b == 255));
}
