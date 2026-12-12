use super::*;

// Independent v1 reference: round trips alone cannot detect simultaneous
// changes to the writer and reader's carrier order.
fn v1_indices(count: usize, key: &str, domain: &[u8]) -> Vec<usize> {
    let mut order: Vec<_> = (0..count).collect();
    for (draw, i) in (1..count).rev().enumerate() {
        let mut input = b"Otter.IWM.Perm.v1\0".to_vec();
        input.extend_from_slice(domain);
        input.push(0);
        input.extend_from_slice(key.as_bytes());
        input.extend_from_slice(&((draw / 4) as u32).to_le_bytes());
        let hash = digest(&SHA256, &input);
        let offset = draw % 4 * 8;
        let random = u64::from_le_bytes(hash.as_ref()[offset..offset + 8].try_into().unwrap());
        order.swap(i, (random % (i as u64 + 1)) as usize);
    }
    order
}

#[test]
fn shuffled_carriers_match_v1_across_random_pool_boundaries() {
    for domain in [b"DCT8x8", b"DWT4x4", b"LSB-G1"] {
        for key in ["", "水印-key"] {
            for count in [0, 1, 2, 5, 6, 9, 10, 1031] {
                let mut slots: Vec<_> = (0..count).map(|i| 17 + 4 * i).collect();
                shuffle(&mut slots, key, domain);
                let expected: Vec<_> = v1_indices(count, key, domain)
                    .into_iter()
                    .map(|i| 17 + 4 * i)
                    .collect();
                assert_eq!(slots, expected, "domain={domain:?} count={count}");
            }
        }
    }
}

#[test]
fn opaque_block_offsets_ignore_partial_edges_and_preserve_alpha_cutoff() {
    let mut pixels = [0, 0, 0, 245u8].repeat(19 * 17);
    pixels[(19 * 7 + 7) * 4 + 3] = 244;
    pixels[(19 * 16 + 1) * 4 + 3] = 0;
    assert_eq!(
        opaque_starts::<8>(&pixels, 19, 17),
        [8 * 4, 8 * 19 * 4, (8 * 19 + 8) * 4]
    );
    let starts = opaque_starts::<4>(&pixels, 19, 17);
    assert_eq!(starts.len(), 15);
    assert_eq!(starts[5], (4 * 19 + 8) * 4);
    assert_eq!(starts[14], (12 * 19 + 12) * 4);
}

#[test]
fn vote_folding_preserves_partial_repetitions_ties_and_confidence() {
    let alg = Algorithm::Dwt;
    let key = "test-key";
    for len in 1..=MAX_PAYLOAD_BYTES {
        let payload = "x".repeat(len);
        let bits = pack_bits(&payload, alg, key).unwrap();
        let packet: Vec<_> = bits
            .iter()
            .map(|&b| if b == 1 { 1.0 } else { -1.0 })
            .collect();
        // Force one bit to depend on a partial final copy, including at the
        // prefix/CRC split. A zero-sum vote must still decode as one.
        for pos in [0, 31, 32, 47, 48, bits.len() - 2] {
            let mut votes = packet.repeat(2);
            votes[pos] *= -1.0;
            let tied = decode_votes(&votes, alg, key);
            assert_eq!(tied.is_some(), bits[pos] == 1, "len={len} pos={pos}");
            votes.extend_from_slice(&packet[..=pos]);
            let hit = decode_votes(&votes, alg, key).expect("partial copy resolves the tie");
            assert_eq!(hit.payload, payload, "len={len} pos={pos}");
            assert_eq!(hit.algorithm, alg);
            let n = votes.len() as f32;
            assert_eq!(hit.confidence, (n - 2.0) / n, "len={len} pos={pos}");
        }
    }
}

fn synthetic_bgra(width: u32, height: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let b = ((x * 7 + y * 3 + 40) % 200 + 24) as u8;
            let g = ((x * 5 + y * 11 + 30) % 200 + 24) as u8;
            let r = ((x * 13 + y * 7 + 20) % 200 + 24) as u8;
            buf.extend_from_slice(&[b, g, r, 255]);
        }
    }
    buf
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    assert!(!a.is_empty() && a.len() % 4 == 0);
    let mut mse = 0.0f64;
    let mut count = 0usize;
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        for c in 0..3 {
            let d = f64::from(pa[c]) - f64::from(pb[c]);
            mse += d * d;
            count += 1;
        }
    }
    mse /= count as f64;
    if mse <= 1e-9 {
        99.0
    } else {
        10.0 * (255.0f64 * 255.0 / mse).log10()
    }
}

#[test]
fn grouped_frequency_detection_keeps_v1_ties_and_cancellation_boundaries() {
    let hit = |algorithm| {
        Some(Detection {
            algorithm,
            payload: "test".into(),
            confidence: 1.0,
        })
    };
    let choose = |lsb| {
        best_detection(
            [None, hit(Algorithm::Dct), None],
            [hit(Algorithm::Dwt), None, None],
            lsb,
        )
        .unwrap()
        .algorithm
    };
    assert_eq!(choose(None), Algorithm::Dct);
    assert_eq!(choose(hit(Algorithm::Lsb)), Algorithm::Lsb);
    let mut pixels = synthetic_bgra(128, 128);
    embed_bgra(
        &mut pixels,
        128,
        128,
        "test",
        Algorithm::Dct,
        Strength::Standard,
        "k",
    )
    .unwrap();
    for cancel_at in 1..=9 {
        let calls = std::cell::Cell::new(0);
        let result = detect_bgra_with_cancel(&pixels, 128, 128, "k", || {
            calls.set(calls.get() + 1);
            calls.get() == cancel_at
        });
        assert_eq!(calls.get(), cancel_at.min(8));
        assert_eq!(
            result.map(|d| d.payload),
            (cancel_at == 9).then(|| "test".to_owned())
        );
    }
}

#[test]
fn each_strength_reuses_the_same_transform_and_preserves_vote_confidence() {
    let (w, h) = (257, 197);
    let mut base = synthetic_bgra(w, h);
    for px in base.chunks_exact_mut(4).step_by(401) {
        px.fill(0);
    }
    for alg in [Algorithm::Dct, Algorithm::Dwt] {
        for (i, strength) in [Strength::Standard, Strength::Robust, Strength::Gentle]
            .into_iter()
            .enumerate()
        {
            let mut buf = base.clone();
            embed_bgra(&mut buf, w, h, "verify", alg, strength, "key").unwrap();
            let (diffs, steps) = if alg == Algorithm::Dct {
                (
                    dct::differences(&buf, w as usize, h as usize, "key"),
                    [18., 28., 12.],
                )
            } else {
                (
                    dwt::differences(&buf, w as usize, h as usize, "key"),
                    [14., 22., 8.],
                )
            };
            let votes: Vec<_> = diffs
                .iter()
                .map(|&v| -(v * std::f32::consts::PI * 2.0 / steps[i]).cos())
                .collect();
            let reference = decode_votes(&votes, alg, "key").unwrap();
            let once = frequency_candidates(
                alg,
                "key",
                &|| false,
                || diffs,
                if alg == Algorithm::Dct {
                    dct::step_size
                } else {
                    dwt::step_size
                },
            )
            .unwrap();
            assert_eq!(once[i].as_ref(), Some(&reference));
            assert_eq!(detect_bgra(&buf, w, h, "key").unwrap(), reference);
        }
    }
}

#[test]
fn dct_dwt_and_lsb_roundtrip_blind_detect_and_keep_high_psnr() {
    let (w, h) = (256, 192);
    let base = synthetic_bgra(w, h);
    let cases = [
        ("dct-default", Algorithm::Dct, Strength::Standard, "", 38.0),
        (
            "dct-keyed-robust",
            Algorithm::Dct,
            Strength::Robust,
            "secret-42",
            34.0,
        ),
        (
            "dwt-gentle",
            Algorithm::Dwt,
            Strength::Gentle,
            "wavelet",
            41.0,
        ),
        ("dwt-standard", Algorithm::Dwt, Strength::Standard, "", 38.0),
        (
            "lsb-lossless",
            Algorithm::Lsb,
            Strength::Standard,
            "pin-key",
            50.0,
        ),
    ];
    for (name, alg, strength, key, min_psnr) in cases {
        let mut buf = base.clone();
        let payload = "Otter|2026-12-04|10:45";
        embed_bgra(&mut buf, w, h, payload, alg, strength, key).expect(name);
        let quality = psnr(&base, &buf);
        assert!(
            quality >= min_psnr,
            "{name}: PSNR {quality:.2} dB below {min_psnr} dB"
        );
        let hit = detect_bgra(&buf, w, h, key).expect(name);
        assert_eq!(hit.algorithm, alg, "{name}");
        assert_eq!(hit.payload, payload, "{name}");
        assert!(hit.confidence > 0.85, "{name}: {}", hit.confidence);
        assert!(buf.chunks_exact(4).all(|pixel| pixel[3] == 255), "{name}");
        // Wrong key must not decode protected payload.
        assert!(
            detect_bgra(&buf, w, h, "wrong-key").is_none(),
            "{name} leaked with wrong key"
        );
    }
    // Unwatermarked source must never trigger a false detection.
    assert!(detect_bgra(&base, w, h, "").is_none());
}

#[test]
fn dct_and_dwt_survive_quantization_perturbation_and_lossy_policy_upgrades_lsb() {
    let (w, h) = (256, 192);
    let base = synthetic_bgra(w, h);
    for alg in [Algorithm::Dct, Algorithm::Dwt] {
        let mut buf = base.clone();
        embed_bgra(
            &mut buf,
            w,
            h,
            "Otter|lossy-ok",
            alg,
            Strength::Robust,
            "k1",
        )
        .unwrap();
        // Simulate bounded ±2 channel jitter, not a real lossy codec.
        for (i, px) in buf.chunks_exact_mut(4).enumerate() {
            let jitter = ((i % 5) as i16) - 2;
            for c in 0..3 {
                px[c] = (i16::from(px[c]) + jitter).clamp(0, 255) as u8;
            }
        }
        let hit = detect_bgra(&buf, w, h, "k1").expect("survives lossy jitter");
        assert_eq!(
            (hit.algorithm, hit.payload.as_str()),
            (alg, "Otter|lossy-ok")
        );
    }
    let cfg = Config {
        enabled: true,
        algorithm: Algorithm::Lsb,
        ..Config::default()
    };
    assert_eq!(cfg.effective_algorithm(false), Algorithm::Lsb);
    assert_eq!(cfg.effective_algorithm(true), Algorithm::Dct);
    let original = [0, 0, 0, 255, 0, 0, 0, 255];
    let changed = [0, 0, 0, 255, 0, 8, 0, 255];
    assert_eq!(
        residual_map_bgra(&original, &changed, 32),
        [13, 18, 11, 255, 69, 255, 228, 255]
    );
}

#[test]
fn residual_map_saturates_full_contrast_at_maximum_gain() {
    let original = [0, 0, 0, 255];
    let changed = [255, 255, 255, 255];
    assert_eq!(
        residual_map_bgra(&original, &changed, u8::MAX),
        [69, 255, 228, 255]
    );
}

fn mixed_alpha_pixels() -> Vec<u8> {
    let px = |i: usize| match (i + 2) % 3 {
        0 => [0, 0, 0, 0],
        1 => [10, 24, 30, 96],
        _ => [30, 60, 120, 255],
    };
    (0..384).flat_map(px).collect()
}

#[test]
fn lsb_uses_only_opaque_carriers_in_a_mixed_alpha_image() {
    const PAYLOAD: &str = "Otter";
    let base = mixed_alpha_pixels();
    let mut marked = base.clone();
    embed_bgra(
        &mut marked,
        24,
        16,
        PAYLOAD,
        Algorithm::Lsb,
        Strength::Standard,
        "test-key",
    )
    .unwrap();
    for (index, (before, after)) in base.chunks_exact(4).zip(marked.chunks_exact(4)).enumerate() {
        if before[3] != 255 {
            assert_eq!(before, after, "nonopaque pixel {index}");
        }
    }
    let hit = detect_bgra(&marked, 24, 16, "test-key").unwrap();
    assert_eq!(
        (hit.algorithm, hit.payload.as_str()),
        (Algorithm::Lsb, PAYLOAD)
    );
}

#[test]
fn lsb_detection_keeps_reading_older_mixed_alpha_marks() {
    const PAYLOAD: &str = "Legacy";
    let mut marked = mixed_alpha_pixels();
    let key = "test-key";
    let bits = pack_bits(PAYLOAD, Algorithm::Lsb, key).unwrap();
    let carriers = marked.chunks_exact(4).filter(|px| px[3] == 255).count();
    assert!(bits.len() <= carriers, "legacy writer needs a full packet");
    let order = v1_indices(carriers, key, b"LSB-G1");
    for (index, pixel) in order.into_iter().enumerate() {
        let green = &mut marked[pixel * 4 + 1];
        *green = (*green & !1) | bits[index % bits.len()];
    }
    let hit = detect_bgra(&marked, 24, 16, key).unwrap();
    assert_eq!(
        (hit.algorithm, hit.payload.as_str()),
        (Algorithm::Lsb, PAYLOAD)
    );
}

#[test]
fn lsb_rejects_insufficient_opaque_carriers_without_changing_pixels() {
    let base = [10, 24, 30, 96].repeat(128);
    let mut marked = base.clone();
    assert_eq!(
        embed_bgra(
            &mut marked,
            16,
            8,
            "Otter",
            Algorithm::Lsb,
            Strength::Standard,
            "test-key",
        ),
        Err(Error::ImageTooSmall)
    );
    assert_eq!(marked, base);
}
