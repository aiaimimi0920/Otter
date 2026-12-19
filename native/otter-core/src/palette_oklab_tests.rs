use super::*;

#[test]
fn palette_rank_preserves_tied_colors_and_remainder_priority() {
    for n in 0..=CLUSTERS {
        for mut pattern in 0..3_usize.pow(n as u32) {
            let mut rows = Vec::new();
            for i in 0..n {
                rows.push((i, pattern % 3));
                pattern /= 3;
            }
            let mut expected = rows.clone();
            expected.sort_by_key(|&(_, weight)| std::cmp::Reverse(weight));
            rank(&mut rows, |&(_, weight)| weight);
            assert_eq!(rows, expected);
        }
    }
    let equal = [Cluster {
        count: 1,
        ..Cluster::default()
    }; 6];
    assert_eq!(shares(&equal, 100), [17, 17, 17, 17, 16, 16]);
    assert_eq!(shares(&equal, 1000), [167, 167, 167, 167, 166, 166]);
}

#[test]
fn palette_oklab_extracts_six_real_colors_without_transparent_padding_or_noise() {
    let expected = [
        ([15, 23, 42], 34),
        ([56, 189, 248], 22),
        ([248, 250, 252], 16),
        ([99, 102, 241], 13),
        ([16, 185, 129], 9),
        ([245, 158, 11], 6),
    ];
    let mut data = vec![0; 180 * 90 * 4];
    for y in 40..50 {
        let mut x = 40;
        for ([r, g, b], width) in expected {
            for _ in 0..width {
                let i = (y * 180 + x) * 4;
                data[i..i + 4].copy_from_slice(&[b, g, r, 255]);
                x += 1;
            }
        }
    }
    for (x, y) in [(42, 43), (45, 48)] {
        let i = (y * 180 + x) * 4;
        data[i..i + 4].copy_from_slice(&[255, 0, 255, 255]);
    }
    let extract = || extract_top_palette(&data, 180, 90, 720).unwrap();
    let palette = extract();
    assert_eq!(
        palette.swatches.iter().map(|s| s.rgb).collect::<Vec<_>>(),
        expected.map(|e| e.0)
    );
    assert_eq!(
        palette
            .swatches
            .iter()
            .map(|s| u16::from(s.percent))
            .sum::<u16>(),
        100
    );
    assert_eq!(
        palette
            .swatches
            .iter()
            .map(|s| s.share_permille)
            .sum::<u16>(),
        1000
    );
    for (swatch, (_, expected)) in palette.swatches.iter().zip(expected) {
        assert!(swatch.percent.abs_diff(expected as u8) <= 1);
    }
    for _ in 0..10 {
        assert_eq!(extract().swatches, palette.swatches);
    }
    assert!(palette.css().contains("--otter-color-1: #0F172A;"));
}

#[test]
fn palette_oklab_unpremultiplies_and_never_classifies_transparent_pixels() {
    let data = [0, 0, 128, 128, 0, 0, 29, 29, 0, 128, 0, 128];
    let p = extract_top_palette(&data, 3, 1, 12).unwrap();
    assert_eq!(p.swatches.len(), 2);
    assert!(p.swatches.iter().any(|s| s.rgb == [255, 0, 0]));
    assert_eq!(p.classify(&data[4..8]), 255);
    assert!(extract_top_palette(&[0; 4], 1, 1, 4).is_none());
    assert!(extract_top_palette(&data, 3, 1, 11).is_none());
}

#[test]
fn palette_oklab_assignment_matches_scalar_distance_and_tie_breaks() {
    let centers = [
        [0.25, 0., 0.],
        [0.75, 0., 0.],
        [0.5, 0.25, 0.],
        [0.5, 0., 0.25],
        [0.25, 0., 0.],
        [0.5, 0.25, 0.25],
        [0.5, 0.25, -0.25],
        [0.5, 0., -0.25],
    ];
    let mut seed = 0xfeedd0d0u32;
    for n in 1..=centers.len() {
        let centers = &centers[..n];
        let assignment = Assignment::new(centers);
        let samples = [[0.5, 0., 0.], [0.25, 0., 0.]]
            .into_iter()
            .chain(std::iter::repeat_with(|| {
                std::array::from_fn(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    (seed & 255) as f32 / 256. - 0.25
                })
            }))
            .take(1026);
        for sample in samples {
            let (index, distance) = assignment.closest(sample);
            let (expected, scalar) = nearest(sample, centers);
            assert_eq!((index, distance.to_bits()), (expected, scalar.to_bits()));
        }
    }
}
