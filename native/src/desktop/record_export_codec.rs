//! Transcode only the sealed, private lossless animation. One decoded canvas
//! at a time; timestamps refer to displayed pixels (not to WGC arrival slots).
#[path = "record_export_sink.rs"]
mod export_sink;
#[path = "record_export_plan_encode.rs"]
mod plan_encode;
use export_sink::{decode_scaled_bgra, Sink};

use otter_core::{record_timecode::ScalePreset, record_timeline_edits::TimelinePlan};
use otter_media::record_frame_scale::scale_into;
use otter_runtime::{
    pixels::{self, Pixels},
    record_anim_encode::Gif,
    record_apng_encode::Apng,
    record_mf_mp4::Mp4,
    record_session::Recording,
    record_webp::Webp,
};
use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, Write},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Format {
    Webp,
    Apng,
    Gif,
    Mp4,
}

impl Format {
    pub(in crate::desktop) fn extension(self) -> &'static str {
        match self {
            Self::Webp => "webp",
            Self::Apng => "png",
            Self::Gif => "gif",
            Self::Mp4 => "mp4",
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::desktop) struct Choice {
    pub format: Format,
    pub range: Option<[u32; 2]>,
    pub scale: ScalePreset,
    pub strip_audio: bool,
    pub plan: Option<TimelinePlan>,
}

impl Choice {
    pub fn full(format: Format) -> Self {
        Self {
            format,
            range: None,
            scale: ScalePreset::Original,
            strip_audio: false,
            plan: None,
        }
    }
}

const LIMIT: u64 = otter_runtime::record_webp::MAX_RECORD_BYTES;
const DECODER_MEMORY_LIMIT: usize = 256 << 20;

fn check(stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Acquire) {
        Err(io::Error::other("recording export cancelled"))
    } else {
        Ok(())
    }
}

fn prepare_source(source: &mut Recording, out: &mut File, stop: &AtomicBool) -> io::Result<()> {
    check(stop)?;
    source.rewind()?;
    if out.metadata()?.len() != 0 || out.stream_position()? != 0 || source.encoded_len() > LIMIT {
        return Err(io::Error::other("invalid recording extent"));
    }
    Ok(())
}

fn copy_recording(source: &mut Recording, out: &mut File, stop: &AtomicBool) -> io::Result<()> {
    let mut buf = [0; 65536];
    loop {
        check(stop)?;
        let n = source.read(&mut buf)?;
        if n == 0 {
            return check(stop);
        }
        out.write_all(&buf[..n])?;
    }
}

pub(in crate::desktop) fn copy_direct_mp4(
    source: &mut Recording,
    out: &mut File,
    stop: &AtomicBool,
) -> io::Result<()> {
    if !source.direct_mp4() || source.has_audio() {
        return Err(io::Error::other("expected a sealed direct MP4"));
    }
    prepare_source(source, out, stop)?;
    copy_recording(source, out, stop)
}

pub(in crate::desktop) fn encode(
    mut source: Recording,
    out: &mut File,
    choice: Choice,
    stop: &AtomicBool,
) -> io::Result<()> {
    let has_edits = choice.plan.is_some_and(|p| !p.is_empty());
    if source.direct_mp4() {
        if choice.format != Format::Mp4
            || choice.range.is_some()
            || has_edits
            || choice.scale != ScalePreset::Original
        {
            return Err(io::Error::other(
                "streamed MP4 requires unchanged full export",
            ));
        }
        return copy_direct_mp4(&mut source, out, stop);
    }
    prepare_source(&mut source, out, stop)?;
    let raw_audio = source.take_audio();
    let audio = if choice.format != Format::Mp4 {
        if raw_audio.is_some() && !choice.strip_audio {
            return Err(io::Error::other("audio grant requires MP4"));
        }
        None
    } else {
        raw_audio
    };
    if choice.format == Format::Webp
        && choice.range.is_none()
        && !has_edits
        && choice.scale == ScalePreset::Original
    {
        return copy_recording(&mut source, out, stop);
    }
    let fps = source.fps();
    let dec = image_webp::WebPDecoder::new(BufReader::new(source)).map_err(io::Error::other)?;
    let ((w, h), duration) = (dec.dimensions(), dec.loop_duration());
    if !dec.is_animated()
        || !(1..=u64::from(otter_runtime::record_webp::MAX_DURATION_MS)).contains(&duration)
        || !(1..=otter_runtime::record_webp::MAX_DURATION_MS * 60 / 1000)
            .contains(&dec.num_frames())
        || w == 0
        || h == 0
        || w.max(h) > 16384
        || w * h > 3840 * 2160
    {
        return Err(io::Error::other("invalid recording timeline"));
    }
    if let Some(plan) = choice.plan.filter(|p| !p.is_empty()) {
        return plan_encode::encode_planned(dec, out, choice, plan, audio, fps, duration, stop);
    }
    // The browser delay floor applies to unedited exports too (e.g. 60 fps).
    if choice.format == Format::Gif {
        let [a, b] = choice.range.unwrap_or([0, duration as u32]);
        let plan = TimelinePlan::new(a, b);
        return plan_encode::encode_planned(dec, out, choice, plan, audio, fps, duration, stop);
    }
    plan_encode::encode_trimmed(dec, out, choice, audio, fps, duration, stop)
}
