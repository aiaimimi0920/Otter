use super::*;
use crate::record_session::audio::fixture::sine_track;
use crate::record_timeline_edits::SegmentOp;

fn decode_samples(bytes: &[u8]) -> Vec<i16> {
    bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect()
}

#[test]
fn cut_crossfade_preserves_a_constant_signal_and_smooths_a_dc_step() {
    for (from, to) in [(12_000i16, 12_000i16), (-12_000, 12_000)] {
        let fade = FADE_SAMPLES / 2;
        let mut pcm = [from; FADE_SAMPLES];
        pcm[fade..].fill(to);
        let mut pcm: Vec<u8> = pcm.into_iter().flat_map(i16::to_le_bytes).collect();
        crossfade_cut(&mut pcm, fade, fade);
        let samples = decode_samples(&pcm);
        assert_eq!(samples[0], from);
        assert_eq!(samples[FADE_SAMPLES - 1], to);
        assert!(samples.windows(2).all(|p| p[0].abs_diff(p[1]) <= 100));
        if from == to {
            assert!(samples.into_iter().all(|sample| sample == from));
        }
    }
}

fn zero_crossings(samples: &[i16]) -> usize {
    samples
        .windows(2)
        .filter(|p| (p[0] < 0) != (p[1] < 0))
        .count()
}

fn rms(samples: &[i16]) -> f64 {
    let sum: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (sum / samples.len().max(1) as f64).sqrt()
}

#[test]
fn cut_splice_aligns_samples_and_applies_8ms_cosine_declick() {
    let track = sine_track(&[(1_000, 400.0), (2_000, 800.0), (1_000, 1200.0)]);
    let mut plan = TimelinePlan::full(4_000);
    plan.upsert_segment(1_000, 3_000, SegmentOp::Cut).unwrap();
    let stop = AtomicBool::new(false);

    let out = render_edited_pcm(&track, &plan, 2_000, &stop).unwrap();
    assert_eq!(out.len(), 96_000 * 2);
    let samples = decode_samples(&out);

    // First half (~0.1s..0.9s) keeps 400 Hz -> ~80 crossings per 100ms.
    let first_hz = zero_crossings(&samples[4_800..28_800]);
    assert!(
        first_hz.abs_diff(400) < 12,
        "first half crossings: {first_hz}"
    );
    // Second half (~1.1s..1.9s) keeps 1200 Hz -> ~1200 crossings per 500ms.
    let second_hz = zero_crossings(&samples[52_800..76_800]);
    assert!(
        second_hz.abs_diff(1_200) < 20,
        "second half crossings: {second_hz}"
    );

    // Splice boundary at sample 48_000 has smooth crossfade (no full-scale step jump).
    let max_step = samples[47_990..48_010]
        .windows(2)
        .map(|w| (i32::from(w[1]) - i32::from(w[0])).abs())
        .max()
        .unwrap();
    assert!(
        max_step < 1_000,
        "splice boundary step {max_step} too large for 8ms crossfade"
    );
}

#[test]
fn hann_ola_4x_and_2x_compress_duration_while_preserving_fundamental_pitch() {
    let track = sine_track(&[(1_000, 400.0), (2_000, 800.0), (1_000, 1200.0)]);
    let stop = AtomicBool::new(false);

    // 4x on 1000..3000ms -> output 2500ms = 120_000 samples.
    let mut plan4 = TimelinePlan::full(4_000);
    plan4
        .upsert_segment(1_000, 3_000, SegmentOp::Speed4x)
        .unwrap();
    let out4 = render_edited_pcm(&track, &plan4, 2_500, &stop).unwrap();
    assert_eq!(out4.len(), 120_000 * 2);
    let s4 = decode_samples(&out4);
    let mid_4x = &s4[49_000..71_000];
    let crossings_4x = zero_crossings(mid_4x);
    let expected_800hz = (22_000.0 / 48_000.0 * 800.0 * 2.0) as usize;
    assert!(
        crossings_4x.abs_diff(expected_800hz) < 40,
        "4x OLA must preserve ~800Hz pitch ({expected_800hz}), got {crossings_4x}"
    );

    // 2x on 1000..3000ms -> output 3000ms = 144_000 samples.
    let mut plan2 = TimelinePlan::full(4_000);
    plan2
        .upsert_segment(1_000, 3_000, SegmentOp::Speed2x)
        .unwrap();
    let out2 = render_edited_pcm(&track, &plan2, 3_000, &stop).unwrap();
    assert_eq!(out2.len(), 144_000 * 2);
    let s2 = decode_samples(&out2);
    let mid_2x = &s2[50_000..94_000];
    let crossings_2x = zero_crossings(mid_2x);
    let expected_2x = (44_000.0 / 48_000.0 * 800.0 * 2.0) as usize;
    assert!(
        crossings_2x.abs_diff(expected_2x) < 60,
        "2x OLA must preserve ~800Hz pitch ({expected_2x}), got {crossings_2x}"
    );
}

#[test]
fn aligned_ola_preserves_nonintegral_period_pitch_and_signal_energy() {
    let stop = AtomicBool::new(false);
    for hz in [80.0, 150.0, 173.0, 440.0, 450.0] {
        let track = sine_track(&[(2_000, hz)]);
        for (factor, op) in [(2, SegmentOp::Speed2x), (4, SegmentOp::Speed4x)] {
            let case = format!("{hz} Hz / {factor}x");
            let mut plan = TimelinePlan::full(2_000);
            plan.upsert_segment(0, 2_000, op).unwrap();
            let out = render_edited_pcm(&track, &plan, 2_000 / factor, &stop).unwrap();
            assert_eq!(out.len(), (2_000 / factor * 48 * 2) as usize, "{case}");
            let samples = decode_samples(&out);
            let mid = &samples[OLA_WIN..samples.len() - OLA_WIN];
            let expected = (mid.len() as f64 / 48_000.0 * f64::from(hz) * 2.0).round() as usize;
            assert!(
                zero_crossings(mid).abs_diff(expected) <= 2,
                "{case}: pitch changed"
            );
            let nominal_rms = 16_000.0 / 2.0f64.sqrt();
            assert!(
                (rms(mid) / nominal_rms - 1.0).abs() < 0.02,
                "{case}: overlapping grains cancelled the waveform"
            );
            for block in mid.chunks_exact(OLA_WIN) {
                assert!(
                    (rms(block) / nominal_rms - 1.0).abs() < 0.06,
                    "{case}: periodic amplitude loss"
                );
            }
        }
    }
}

#[test]
fn aligned_ola_never_reads_audio_outside_the_trimmed_piece() {
    let track = sine_track(&[(200, 450.0), (2_000, 0.0), (200, 450.0)]);
    let mut plan = TimelinePlan::new(200, 2_200);
    plan.upsert_segment(200, 2_200, SegmentOp::Speed4x).unwrap();
    let out = render_edited_pcm(&track, &plan, 500, &AtomicBool::new(false)).unwrap();
    assert_eq!(out.len(), 500 * 48 * 2);
    assert!(out.iter().all(|&byte| byte == 0));
}

#[test]
fn aligned_ola_keeps_short_piece_bounds_silence_and_cancellation() {
    let stop = AtomicBool::new(false);
    for count in [1, 47, OLA_HOP_S, OLA_WIN, OLA_WIN + 1] {
        for value in [0i16, 12_345] {
            let source: Vec<u8> = std::iter::repeat_n(value, count)
                .flat_map(i16::to_le_bytes)
                .collect();
            let mut out = vec![0x5a; (count + 2) * 2];
            hann_ola_compress(&source, 4, &mut out, 1, count, &stop).unwrap();
            assert_eq!(&out[..2], &[0x5a; 2]);
            assert_eq!(&out[out.len() - 2..], &[0x5a; 2]);
            assert!(decode_samples(&out[2..out.len() - 2])
                .into_iter()
                .all(|sample| sample == value));
        }
    }
    stop.store(true, Ordering::Release);
    let source = vec![0; OLA_WIN * 4];
    assert!(aligned_grain_start(&source, OLA_WIN, 0, &stop).is_err());
}

#[test]
fn eight_x_mutes_smoothly_and_cancel_or_all_cut_errors_cleanly() {
    let track = sine_track(&[(1_000, 400.0), (1_600, 800.0), (1_000, 1200.0)]);
    let stop = AtomicBool::new(false);
    let mut plan = TimelinePlan::full(3_600);
    plan.upsert_segment(1_000, 2_600, SegmentOp::Speed8x)
        .unwrap();
    // 1000 + 200 + 1000 = 2200ms -> 105_600 samples.
    let out = render_edited_pcm(&track, &plan, 2_200, &stop).unwrap();
    assert_eq!(out.len(), 105_600 * 2);
    let s = decode_samples(&out);
    assert_eq!(rms(&s[48_000..57_600]), 0.0, "8x section must be silent");
    assert!(rms(&s[0..47_000]) > 5_000.0);
    assert!(rms(&s[58_500..]) > 5_000.0);
    // Smooth fade into and out of 8x silence.
    assert!(s[47_999].abs() < 200);
    assert!(s[57_600].abs() < 200);

    let mut cut_all = TimelinePlan::full(3_600);
    cut_all.upsert_segment(0, 3_600, SegmentOp::Cut).unwrap();
    assert!(render_edited_pcm(&track, &cut_all, 0, &stop).is_err());

    let mut combo = TimelinePlan::new(200, 3_400);
    combo.upsert_segment(600, 1_400, SegmentOp::Cut).unwrap();
    combo
        .upsert_segment(1_400, 3_000, SegmentOp::Speed4x)
        .unwrap();
    let out_ms = combo.output_duration_ms();
    assert_eq!(out_ms, 1_200);
    let combo_out = render_edited_pcm(&track, &combo, out_ms, &stop).unwrap();
    assert_eq!(combo_out.len(), 1_200 * 48 * 2);
    let combo_samples = decode_samples(&combo_out);
    let splice_jump = combo_samples[19_190..19_210]
        .windows(2)
        .map(|w| (i32::from(w[1]) - i32::from(w[0])).abs())
        .max()
        .unwrap();
    assert!(splice_jump < 1_200, "combo splice jump {splice_jump}");

    stop.store(true, Ordering::Release);
    assert!(render_edited_pcm(&track, &plan, 2_200, &stop).is_err());
}
