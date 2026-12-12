use super::*;
fn plane(size: Size, offset: Position, data: &[[u8; 4]]) -> Plane {
    Plane {
        size,
        offset,
        pixels: data.concat().into(),
    }
}
#[test]
fn clipped_negative_origin_is_premultiplied_and_hidden_rgb_is_not_exported() {
    let base = plane(
        (3, 1),
        (0, 0),
        &[[100, 0, 0, 255], [100, 0, 0, 255], [9, 9, 9, 0]],
    );
    let overlay = plane(
        (3, 1),
        (-1, 0),
        &[[0; 4], [0, 128, 0, 128], [0, 0, 255, 255]],
    );
    let pixels = compose(base.size, [(base, 255), (overlay, 128)], || false).unwrap();
    assert_eq!(&pixels[..], &[75, 64, 0, 255, 50, 0, 128, 255, 0, 0, 0, 0]);
}

#[test]
fn base_initialization_matches_source_over_and_stops_before_a_partial_row() {
    let size = (19, 3);
    let mut src = [[19, 1, 0, 37]; 57];
    src[19] = [255, 0, 136, 0];
    src[34] = [129, 128, 5, 128];
    src[37] = [13, 17, 91, 13];
    src[38..].fill([0, 0, 0, 0]);
    let base = plane(size, (0, 0), &src);
    let output = compose(size, [(base.clone(), 255)], || false).unwrap();
    let expected = src.map(|p| p.map(|c| c.min(p[3]))).concat();
    assert_eq!(&output[..], expected);
    assert_eq!(&base.pixels[..], src.concat());
    assert!(!output.same_storage(&base.pixels));

    let checks = std::cell::Cell::new(0);
    assert!(matches!(
        compose(size, [(base, 255)], || {
            checks.set(checks.get() + 1);
            checks.get() == 3
        }),
        Err(LayerError::Cancelled)
    ));
    let short = plane(size, (0, 0), &src[..56]);
    assert!(matches!(
        compose(size, [(short, 255)], || false),
        Err(LayerError::Invalid)
    ));
}

#[test]
fn mixed_rows_match_scalar_source_over_including_hidden_rgb_and_clipped_tails() {
    // Include all alpha pairs, non-premultiplied source channels and a non-aligned crop.
    let size = (257, 256);
    let mut src = Vec::new();
    let mut dst = Vec::new();
    for a in 0..=255u8 {
        src.push([255; 4]);
        for i in 0..=255u8 {
            src.push([i, !i, i.rotate_left(3), a.wrapping_add(i)]);
            dst.push([i, i.rotate_left(2), !i, 255]);
        }
        src.push([91, 128, 255, 0]);
        dst.push([11, 12, 13, 17]);
    }
    let layer = plane((258, size.1), (-1, 0), &src);
    for opacity in [0, 1, 63, 127, 128, 193, 254, 255] {
        let mut actual = dst.concat();
        layer.over(&mut actual, size, opacity, &|| false).unwrap();
        for (index, (pixel, &base)) in actual.chunks_exact(4).zip(&dst).enumerate() {
            let s = src[index + index / 257 + 1];
            let expected: [u8; 4] = std::array::from_fn(|i| {
                mul(s[i].min(s[3]), opacity).saturating_add(mul(base[i], 255 - mul(s[3], opacity)))
            });
            assert_eq!(pixel, expected, "index={index} opacity={opacity}");
        }
    }
}

#[test]
fn premultiplied_validation_checks_every_channel_and_partial_block() {
    for len in 0..=23 {
        let mut pixels = [17, 128, 128, 128].repeat(len);
        assert!(is_premultiplied(&pixels));
        for i in 0..len * 4 {
            let valid = pixels[i];
            pixels[i] = if i % 4 == 3 { 127 } else { 129 };
            assert!(!is_premultiplied(&pixels), "byte={i} pixels={len}");
            pixels[i] = valid;
        }
        pixels.push(0);
        assert!(!is_premultiplied(&pixels));
    }
}

#[test]
fn clipped_row_tails_and_transparent_blocks_match_scalar_blending() {
    for count in 1..=23 {
        let mut src = [217, 123, 92, 0].repeat(count);
        src[(count - 1) * 4 + 3] = 123;
        let mut dst = [73, 128, 212, 243].repeat(count);
        let mut expected = dst.clone();
        for (s, d) in src.chunks_exact(4).zip(expected.chunks_exact_mut(4)) {
            for i in 0..4 {
                d[i] = s[i].min(s[3]) + mul(d[i], 255 - s[3]);
            }
        }
        blend_row(&src, &mut dst, 255);
        assert_eq!(dst, expected, "pixels={count}");
    }
}

#[test]
#[ignore = "Release CPU-only 4K layer composition, not session restore or display"]
fn measure_4k_layer_composition() {
    use std::{hint::black_box, time::Instant};
    let size = (3840, 2160);
    let make = |opacity: u8, alpha: fn(u8) -> u8| {
        let row: Vec<_> = (0..size.0)
            .flat_map(|x| {
                let a = alpha(x as u8);
                [a.min(35), (x as u8).min(a), a.min(92), a]
            })
            .collect();
        (
            Plane {
                size,
                offset: (0, 0),
                pixels: row.repeat(size.1 as usize).into(),
            },
            opacity,
        )
    };
    let base = make(255, |_| 255);
    for (name, layer) in [
        ("opaque", make(255, |_| 255)),
        ("half", make(255, |_| 128)),
        ("sparse", make(255, |x| if x < 8 { 128 } else { 0 })),
        ("mixed", make(143, |x| x)),
    ] {
        let mut times = Vec::new();
        let mut fingerprint = None;
        for i in 0..10 {
            let start = Instant::now();
            let output = compose(size, [base.clone(), layer.clone()], || false).unwrap();
            let us = start.elapsed().as_micros();
            if i != 0 {
                times.push(us);
            }
            if i == 9 {
                fingerprint = Some(ring::digest::digest(&ring::digest::SHA256, &output));
            }
            drop(black_box(output));
        }
        times.sort_unstable();
        println!(
            "compose name={name} median_us={} {:?}",
            times[4],
            fingerprint.unwrap()
        );
    }
}
#[test]
#[ignore = "Release CPU-only 4K session kernels; excludes SHA, disk and HWND"]
fn measure_4k_session_kernels() {
    use std::{hint::black_box, time::Instant};
    let size = (3840, 2160);
    let layers: Vec<_> = (0..6)
        .map(|i| {
            let alpha = if i == 0 { 255 } else { 128 };
            let row: Vec<_> = (0..size.0)
                .flat_map(|x| [i * 16, (x % 127) as u8, 92, alpha])
                .collect();
            (
                Plane {
                    size,
                    offset: (0, 0),
                    pixels: row.repeat(size.1 as usize).into(),
                },
                255,
            )
        })
        .collect();
    let mut samples = [Vec::new(), Vec::new(), Vec::new()];
    let mut fingerprint = None;
    for i in 0..10 {
        let start = Instant::now();
        for (layer, _) in &layers {
            assert!(black_box(&layer.pixels)
                .chunks(64 * 1024)
                .all(is_premultiplied));
        }
        let validate = start.elapsed().as_micros();
        let start = Instant::now();
        let output = compose(size, layers.iter().cloned(), || false).unwrap();
        let mix = start.elapsed().as_micros();
        let start = Instant::now();
        let region = crate::alpha_region::build(size.0, size.1, black_box(&output)).unwrap();
        let hit = start.elapsed().as_micros();
        assert!(!region.conservative && region.rectangles.len() == 1);
        if i != 0 {
            for (bucket, time) in samples.iter_mut().zip([validate, mix, hit]) {
                bucket.push(time);
            }
        }
        if i == 9 {
            fingerprint = Some(ring::digest::digest(&ring::digest::SHA256, &output));
        }
    }
    let [validate, mix, hit] = samples.map(|mut times| {
        times.sort_unstable();
        times[4]
    });
    println!(
        "session validate_us={validate} compose_us={mix} hit_us={hit} {:?}",
        fingerprint.unwrap()
    );
}

#[test]
fn trim_and_mask_keep_document_registration() {
    let src = plane((3, 1), (4, -2), &[[0; 4], [3; 4], [9; 4]]);
    let cut = src
        .selected_pixels(&vec![255, 255, 255, 255, 0, 0, 0, 0, 1, 1, 1, 255].into())
        .unwrap();
    assert_eq!((cut.offset, cut.size), ((5, -2), (1, 1)));
    assert_eq!(&cut.pixels[..], &[3; 4]);
    assert_eq!(cut.alpha_at((5, -2)), 3);
    assert_eq!(cut.alpha_at((4, -2)), 0);
    assert_eq!(cut.alpha_at((i32::MIN, 0)), 0);
    assert!(matches!(
        src.selected_pixels(&vec![42; 12].into()),
        Err(LayerError::Invalid)
    ));
}
#[test]
fn brush_interpolates_in_document_coordinates_and_limits_work() {
    let src = plane((8, 1), (-2, 1), &[[0; 4]; 8]);
    let stroke = src.painted(&[(-2, 1), (5, 1)], 1, Some([50; 4])).unwrap();
    assert_eq!(&stroke.pixels[..], &[50; 32]);
    assert_eq!(&src.pixels[..], &[0; 32]);
    let erased = stroke.painted(&[(2, 1)], 1, None).unwrap();
    assert_eq!(erased.alpha_at((2, 1)), 0);
    assert_eq!(erased.alpha_at((-2, 1)), 50);
    assert!(matches!(
        stroke.painted(&[(0, 1), (65536, 1)], 128, None),
        Err(LayerError::Budget)
    ));
}
#[test]
fn rotate_scale_and_rejection_are_atomic() {
    let src = plane((1, 2), (4, 4), &[[13; 4], [73; 4]]);
    let turned = src.transformed(true, 100).unwrap();
    assert_eq!(turned.size, (2, 1));
    assert_eq!(&turned.pixels[..], &[[73; 4], [13; 4]].concat());
    assert_eq!(turned.transformed(false, 200).unwrap().size, (4, 2));
    assert!(matches!(
        compose((8, 8), [(src, 255)], || true),
        Err(LayerError::Cancelled)
    ));
    assert!(matches!(blank((u32::MAX, 4)), Err(LayerError::Invalid)));
}
