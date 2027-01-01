//! Sample the sealed animation off the UI thread. A long hold costs one
//! thumbnail, not one bitmap for every sampling point inside the hold.
use super::*;
use crate::{image::Image, pixels};
use std::io::Seek;

const MAX_PREVIEW_SAMPLES: usize = 48;
const MAX_THUMB_SIDE: u32 = 480;

pub struct Preview {
    pub audio: bool,
    pub waveform: Option<[u8; 64]>,
    pub duration: u32,
    pub fps: u32,
    pub bytes: u64,
    pub dimensions: (u32, u32),
    pub idle_spans: Vec<[u32; 2]>,
    pub auto_zoom_enabled: bool,
    pub cursor_hidden: bool,
    pub pointer_log: Option<otter_core::record_pointer_log::PointerLog>,
    frames: Vec<(u32, Image)>,
    webcam: Vec<(u32, Option<webcam_playback::Sample>)>,
}

impl Preview {
    pub fn has_webcam(&self) -> bool {
        self.webcam.iter().any(|(_, sample)| sample.is_some())
    }

    pub(in crate::record_entry) fn webcam_at(&self, ms: u32) -> Option<&webcam_playback::Sample> {
        let i = self
            .webcam
            .partition_point(|(t, _)| *t <= ms)
            .checked_sub(1)?;
        self.webcam[i].1.as_ref()
    }
    pub fn at(&self, ms: u32) -> &Image {
        let index = self.frames.partition_point(|(t, _)| *t <= ms);
        &self.frames[index.saturating_sub(1)].1
    }
}

fn check(stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Acquire) {
        return Err(io::Error::other("recording preview cancelled"));
    }
    Ok(())
}

fn thumbnail(rgb: &[u8], w: u32, h: u32, stride: usize) -> io::Result<Image> {
    let scale = w.max(h).max(MAX_THUMB_SIDE);
    let width = (w * MAX_THUMB_SIDE / scale).max(1);
    let height = (h * MAX_THUMB_SIDE / scale).max(1);
    let len = (width * height * 4) as usize;
    let lease = pixels::reserve(len).ok_or_else(|| io::Error::other("preview thumbnail budget"))?;
    let mut data = Vec::with_capacity(len);
    for y in 0..height {
        for x in 0..width {
            let offset = ((y * h / height * w) + x * w / width) as usize * stride;
            let p = &rgb[offset..offset + stride];
            if stride == 4 && p[3] != 255 {
                return Err(io::Error::other("unexpected translucent preview"));
            }
            data.extend_from_slice(&[p[2], p[1], p[0], 255]);
        }
    }
    Ok(Image {
        width,
        height,
        pixels: pixels::Pixels::from_reserved(data, lease),
    })
}

pub fn prepare(mut movie: Recording, stop: &AtomicBool) -> io::Result<(Recording, Preview)> {
    check(stop)?;
    movie.rewind()?;
    let bytes = movie.encoded_len();
    let mut decoder = image_webp::WebPDecoder::new(movie.buffered()).map_err(io::Error::other)?;
    let (w, h) = decoder.dimensions();
    let total = decoder.loop_duration();
    if bytes > otter_runtime::record_webp::MAX_RECORD_BYTES
        || !decoder.is_animated()
        || !(1..=u64::from(otter_runtime::record_webp::MAX_DURATION_MS)).contains(&total)
        || !(1..=otter_runtime::record_webp::MAX_DURATION_MS * 60 / 1000)
            .contains(&decoder.num_frames())
        || w.min(h) == 0
        || w.max(h) > 16384
        || w * h > 3840 * 2160
    {
        return Err(io::Error::other("invalid preview extent"));
    }
    let duration = total as u32;
    let target_samples = (decoder.num_frames() as usize)
        .clamp(1, MAX_PREVIEW_SAMPLES)
        .min(duration as usize)
        .max(1);
    let stride = if decoder.has_alpha() { 4 } else { 3 };
    let count = (w * h) as usize;
    let _working = pixels::reserve(count * (2 * stride + 4))
        .ok_or_else(|| io::Error::other("preview decoding budget"))?;
    decoder.set_memory_limit(256 << 20);
    let mut rgb = vec![0; count * stride];
    let mut previous = vec![0; rgb.len()];
    let mut frames = Vec::with_capacity(target_samples);
    let mut idle_spans = Vec::new();
    let mut run_start = 0u32;
    let mut start = 0u32;
    let mut point = 0usize;
    let sample_at = |i: usize| -> u32 {
        if target_samples <= 1 {
            0
        } else {
            ((u64::from(i as u32) * u64::from(duration - 1)) / (target_samples as u64 - 1)) as u32
        }
    };
    for _ in 0..decoder.num_frames() {
        check(stop)?;
        let ms = decoder.read_frame(&mut rgb).map_err(io::Error::other)?;
        let end = start
            .checked_add(ms)
            .filter(|&t| ms > 0 && t <= duration)
            .ok_or_else(|| io::Error::other("invalid preview timeline"))?;
        if start != 0 && rgb != previous {
            if start - run_start >= otter_core::record_timeline_edits::IDLE_MIN_MS {
                idle_spans.push([run_start, start]);
            }
            run_start = start;
        }
        if point < target_samples && sample_at(point) < end {
            frames.push((start, thumbnail(&rgb, w, h, stride)?));
            while point < target_samples && sample_at(point) < end {
                point += 1;
            }
        }
        std::mem::swap(&mut rgb, &mut previous);
        start = end;
    }
    if start != duration || frames.is_empty() {
        return Err(io::Error::other("incomplete preview timeline"));
    }
    if duration - run_start >= otter_core::record_timeline_edits::IDLE_MIN_MS {
        idle_spans.push([run_start, duration]);
    }
    drop(decoder);
    drop((rgb, previous, _working));
    let mut webcam = Vec::new();
    if let Some(track) = movie.webcam_overlay() {
        // Reserve thumbnail slots for camera starts. A brief off/on between
        // regular samples must not leave the camera missing after it reopens.
        let mut times = Vec::with_capacity(MAX_PREVIEW_SAMPLES);
        let mut visible = false;
        for stamp in track.stamps() {
            if stamp.t_ms >= duration {
                break;
            }
            if stamp.visible && !visible && times.len() < MAX_PREVIEW_SAMPLES {
                times.push(stamp.t_ms);
            } else if !stamp.visible && visible {
                webcam.push((stamp.t_ms, None));
            }
            visible = stamp.visible;
        }
        let first = times.first().copied().unwrap_or(0);
        let remaining = MAX_PREVIEW_SAMPLES - times.len();
        for i in 1..=remaining {
            times.push(first + ((duration - 1 - first) as usize * i / remaining) as u32);
        }
        times.sort_unstable();
        times.dedup();
        let mut reader = webcam_playback::Playback::new(&mut *track, Vec::new())?;
        for at in times {
            webcam.push((at, reader.at(at, stop)?));
        }
        drop(reader);
        // Stable order: a decoded sample wins over a same-millisecond off marker.
        webcam.sort_by_key(|(ms, _)| *ms);
        track.rewind()?;
    }
    check(stop)?;
    movie.rewind()?;
    let audio = movie.has_audio();
    let fps = movie.fps();
    let waveform = movie.audio_waveform();
    let auto_zoom_enabled = movie.auto_zoom_enabled();
    let cursor_hidden = movie.cursor_hidden();
    let pointer_log = movie.pointer_log().cloned();
    Ok((
        movie,
        Preview {
            audio,
            fps,
            waveform,
            duration,
            bytes,
            dimensions: (w, h),
            idle_spans,
            auto_zoom_enabled,
            cursor_hidden,
            pointer_log,
            frames,
            webcam,
        },
    ))
}
