use super::*;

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
    let order = permute(carriers, key, b"LSB-G1");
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
