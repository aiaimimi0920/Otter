//! Time-scaled and splice-declicked `48kHz` mono `PCM16` audio editor (`Zeroizing`)
//! supporting `Cut` (`8ms` cosine crossfade), `2x`/`4x` waveform-aligned Hann OLA time
//! compression (pitch-preserving), and `8x` smooth muted silence with exact MP4 alignment.
use crate::{pixels, record_session::audio::Track, record_timeline_edits::TimelinePlan};
use std::{
    f64::consts::PI,
    io,
    sync::atomic::{AtomicBool, Ordering},
};
use zeroize::Zeroizing;

const OLA_WIN: usize = 960; // 20 ms @ 48 kHz
const OLA_HOP_S: usize = 480; // 50% synthesis overlap
const FADE_SAMPLES: usize = 384; // 8 ms @ 48 kHz

pub struct EditedPcm {
    samples: Zeroizing<Vec<u8>>,
    _lease: crate::byte_budget::Lease,
}

impl std::ops::Deref for EditedPcm {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.samples
    }
}

fn check(stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Acquire) {
        Err(io::Error::other("audio edit cancelled"))
    } else {
        Ok(())
    }
}

fn read_sample(pcm: &[u8], idx: usize) -> f64 {
    let o = idx * 2;
    f64::from(i16::from_le_bytes([pcm[o], pcm[o + 1]]))
}

fn write_sample(pcm: &mut [u8], idx: usize, v: f64) {
    let clamped = v.round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
    let bytes = clamped.to_le_bytes();
    let o = idx * 2;
    pcm[o] = bytes[0];
    pcm[o + 1] = bytes[1];
}

fn apply_fade_out(pcm: &mut [u8], end_sample: usize, count: usize) {
    let n = count.min(end_sample);
    if n == 0 {
        return;
    }
    let start = end_sample - n;
    for i in 0..n {
        let gain = 0.5 * (1.0 + (PI * (i as f64 + 1.0) / n as f64).cos());
        let s = read_sample(pcm, start + i);
        write_sample(pcm, start + i, s * gain);
    }
}

fn apply_fade_in(pcm: &mut [u8], start_sample: usize, count: usize, total_samples: usize) {
    let n = count.min(total_samples.saturating_sub(start_sample));
    for i in 0..n {
        let gain = 0.5 * (1.0 - (PI * (i as f64 + 1.0) / n as f64).cos());
        let s = read_sample(pcm, start_sample + i);
        write_sample(pcm, start_sample + i, s * gain);
    }
}

// Reflect the available waveform at each side of the seam. This overlaps real
// audio without reading the cut interval or shortening the output timeline.
fn crossfade_cut(pcm: &mut [u8], seam: usize, half: usize) {
    let mut mixed = Zeroizing::new([0u8; FADE_SAMPLES * 2]);
    let n = 2 * half;
    for i in 0..n {
        let reflected = i.min(n - 1 - i);
        let left = read_sample(pcm, seam - half + reflected);
        let right = read_sample(pcm, seam + half - 1 - reflected);
        let phase = PI * i as f64 / (n - 1) as f64;
        let mix = 0.5 * (1.0 - phase.cos());
        write_sample(&mut mixed[..], i, left + (right - left) * mix);
    }
    pcm[(seam - half) * 2..(seam + half) * 2].copy_from_slice(&mixed[..n * 2]);
}

fn aligned_grain_start(
    src: &[u8],
    expected: usize,
    previous: usize,
    stop: &AtomicBool,
) -> io::Result<usize> {
    let samples = src.len() / 2;
    if samples < OLA_WIN {
        return Ok(expected.min(samples - 1));
    }
    // Search only this admitted piece, within 10 ms of the fixed analysis clock.
    // Matching the preceding grain's tail prevents opposite-phase cancellation.
    let last = samples - OLA_WIN;
    let nominal = expected.min(last);
    let lo = nominal.saturating_sub(OLA_HOP_S);
    let hi = (nominal + OLA_HOP_S).min(last);
    let error = |candidate, stride| {
        (0..OLA_HOP_S)
            .step_by(stride)
            .map(|k| {
                let delta =
                    read_sample(src, previous + OLA_HOP_S + k) - read_sample(src, candidate + k);
                delta * delta
            })
            .sum::<f64>()
    };
    // At most 121 sparse candidates and 15 full-overlap refinements per hop;
    // no PCM copy or duration-sized scratch buffer, with bounded cancellation.
    let mut best = nominal;
    let mut score = error(best, 8);
    for candidate in (lo..=hi).step_by(8) {
        check(stop)?;
        let next = error(candidate, 8);
        if next < score {
            (best, score) = (candidate, next);
        }
    }
    let fine_lo = best.saturating_sub(7).max(lo);
    let fine_hi = (best + 7).min(hi);
    score = error(best, 1);
    for candidate in fine_lo..=fine_hi {
        check(stop)?;
        let next = error(candidate, 1);
        if next < score {
            (best, score) = (candidate, next);
        }
    }
    Ok(best)
}

fn hann_ola_compress(
    src_pcm: &[u8],
    factor: usize,
    dst_pcm: &mut [u8],
    out_start: usize,
    out_len: usize,
    stop: &AtomicBool,
) -> io::Result<()> {
    let src_samples = src_pcm.len() / 2;
    if src_samples == 0 || out_len == 0 {
        return Ok(());
    }
    // At 50% overlap, the two complementary Hann amplitudes sum to 1.
    // Render one synthesis hop at a time; no duration-sized accumulators.
    let ramp: [f64; OLA_HOP_S] =
        std::array::from_fn(|k| 0.5 * (1.0 - (2.0 * PI * (k as f64 + 0.5) / OLA_WIN as f64).cos()));
    let h_a = OLA_HOP_S * factor;
    let mut previous = 0;
    for (hop, out_pos) in (0..out_len).step_by(OLA_HOP_S).enumerate() {
        check(stop)?;
        let current = if hop == 0 {
            0
        } else {
            aligned_grain_start(src_pcm, hop * h_a, previous, stop)?
        };
        let sample = |i| read_sample(src_pcm, usize::min(i, src_samples - 1));
        for (k, &weight) in ramp.iter().take(out_len - out_pos).enumerate() {
            let next = sample(current + k);
            let mixed = if hop == 0 {
                next
            } else {
                let prev = sample(previous + OLA_HOP_S + k);
                prev + (next - prev) * weight
            };
            write_sample(dst_pcm, out_start + out_pos + k, mixed);
        }
        previous = current;
    }
    Ok(())
}

pub fn render_edited_pcm(
    track: &Track,
    plan: &TimelinePlan,
    target_video_end_ms: u32,
    stop: &AtomicBool,
) -> io::Result<EditedPcm> {
    check(stop)?;
    if !plan.is_valid_export() || target_video_end_ms == 0 {
        return Err(io::Error::other("invalid audio edit plan"));
    }
    let target_samples =
        ((u64::from(target_video_end_ms) * 10_000 * 48_000 + 5_000_000) / 10_000_000) as usize;
    let byte_len = target_samples * 2;
    let lease =
        pixels::reserve(byte_len).ok_or_else(|| io::Error::other("edited audio PCM budget"))?;
    let mut out = Zeroizing::new(vec![0u8; byte_len]);
    let mut out_cursor = 0usize;
    let mut prev_piece_len = 0usize;
    let mut prev_had_cut = false;
    let mut prev_was_muted = false;

    for piece in plan.piecewise_pieces() {
        check(stop)?;
        let Some(factor) = piece.factor else {
            prev_had_cut = true;
            continue;
        };
        if out_cursor >= target_samples {
            break;
        }
        let want_samples = (piece.output_eighths() as usize) * 6;
        let piece_samples = want_samples.min(target_samples - out_cursor);
        if piece_samples == 0 {
            continue;
        }
        if factor == 8 {
            if out_cursor > 0 && !prev_was_muted {
                apply_fade_out(&mut out, out_cursor, FADE_SAMPLES.min(prev_piece_len));
            }
            out_cursor += piece_samples;
            prev_piece_len = piece_samples;
            prev_had_cut = false;
            prev_was_muted = true;
            continue;
        }
        let src_pcm = track.slice(piece.src_start, piece.src_end)?;
        if factor == 1 {
            let copy_bytes = (piece_samples * 2).min(src_pcm.len());
            out[out_cursor * 2..out_cursor * 2 + copy_bytes]
                .copy_from_slice(&src_pcm[..copy_bytes]);
        } else {
            hann_ola_compress(
                src_pcm,
                usize::from(factor),
                &mut out,
                out_cursor,
                piece_samples,
                stop,
            )?;
        }
        if prev_had_cut && out_cursor > 0 && !prev_was_muted {
            let half = (FADE_SAMPLES / 2).min(prev_piece_len).min(piece_samples);
            if half > 0 {
                crossfade_cut(&mut out, out_cursor, half);
            }
        } else if prev_was_muted {
            apply_fade_in(
                &mut out,
                out_cursor,
                FADE_SAMPLES.min(piece_samples),
                target_samples,
            );
        }
        out_cursor += piece_samples;
        prev_piece_len = piece_samples;
        prev_had_cut = false;
        prev_was_muted = false;
    }
    Ok(EditedPcm {
        samples: out,
        _lease: lease,
    })
}

#[cfg(test)]
#[path = "record_audio_edit_tests.rs"]
mod tests;
