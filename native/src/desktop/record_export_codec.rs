//! Transcode only the sealed, private lossless animation. One decoded canvas
//! at a time; timestamps refer to displayed pixels (not to WGC arrival slots).
use otter_runtime::{
    pixels::{self, Pixels},
    record_anim_encode::Gif,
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
    Gif,
    Mp4,
}
impl Format {
    pub(in crate::desktop) fn extension(self) -> &'static str {
        match self {
            Self::Webp => "webp",
            Self::Gif => "gif",
            Self::Mp4 => "mp4",
        }
    }
}
#[derive(Clone, Copy)]
pub(in crate::desktop) struct Choice {
    pub format: Format,
    pub range: Option<[u32; 2]>,
}
impl Choice {
    pub fn full(format: Format) -> Self {
        Self {
            format,
            range: None,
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
enum Sink<'a> {
    Webp(Webp<'a, &'a mut File>),
    Gif(Gif<'a, &'a mut File>),
    Mp4(Mp4),
}
fn fill_bgra(
    rgb: &[u8],
    w: usize,
    stride: usize,
    dst: &mut [u8],
    stop: &AtomicBool,
) -> io::Result<()> {
    for (src_row, dst_row) in rgb
        .chunks_exact(w * stride)
        .zip(dst.chunks_exact_mut(w * 4))
    {
        check(stop)?;
        for (p, out_px) in src_row
            .chunks_exact(stride)
            .zip(dst_row.chunks_exact_mut(4))
        {
            if stride == 4 && p[3] != 255 {
                return Err(io::Error::other("unexpected translucent recording"));
            }
            out_px[0] = p[2];
            out_px[1] = p[1];
            out_px[2] = p[0];
            out_px[3] = 255;
        }
    }
    Ok(())
}
impl Sink<'_> {
    fn append_mp4(
        mut m: Mp4,
        p: &[u8],
        from: u32,
        to: u32,
        fps: u32,
        stop: &AtomicBool,
        audio: Option<&[u8]>,
        end_ms: u32,
    ) -> io::Result<Self> {
        let mut sent = 0;
        let boundary = |ms: u32| {
            if ms == end_ms {
                (ms * fps).div_ceil(1000)
            } else {
                (ms * fps + 500) / 1000
            }
        };
        let slots = boundary(from)..boundary(to);
        if audio.is_none() {
            return Ok(Self::Mp4(
                m.silent_span(p, stop, from, to).map_err(io::Error::other)?,
            ));
        }
        for tick in slots {
            m = m
                .frame_until(p, stop, i64::from(end_ms) * 10_000)
                .map_err(io::Error::other)?;
            if let Some(data) = audio {
                let next = (((tick + 1) * 48000 / fps - from * 48) as usize * 2).min(data.len());
                m.pcm(&data[sent..next], stop).map_err(io::Error::other)?;
                sent = next;
            }
        }
        if let Some(data) = audio {
            m.pcm(&data[sent..], stop).map_err(io::Error::other)?;
        }
        Ok(Self::Mp4(m))
    }
    fn append(
        self,
        p: Pixels,
        from: u32,
        to: u32,
        fps: u32,
        stop: &AtomicBool,
        audio: Option<&[u8]>,
        end_ms: u32,
    ) -> io::Result<Self> {
        // Count time-grid points in a half-open span, relative to the trim
        // origin. A held frame preserves its elapsed time without accumulating
        // per-input-frame rounding errors or buffering duplicate images.
        let ticks = |rate: u32| (to * rate).div_ceil(1000) - (from * rate).div_ceil(1000);
        Ok(match self {
            Self::Webp(w) => Self::Webp(w.frame(p, to - from)?),
            Self::Gif(g) => {
                let n = ticks(100);
                Self::Gif(if n == 0 { g } else { g.frame(p, n as u16)? })
            }
            Self::Mp4(m) => return Self::append_mp4(m, &p, from, to, fps, stop, audio, end_ms),
        })
    }
    fn finish(self, stop: &AtomicBool) -> io::Result<()> {
        match self {
            Self::Webp(w) => {
                w.finish()?;
            }
            Self::Gif(g) => {
                g.finish()?;
            }
            Self::Mp4(m) => m.finish(stop).map_err(io::Error::other)?,
        }
        check(stop)
    }
}
pub(in crate::desktop) fn encode(
    mut source: Recording,
    out: &mut File,
    choice: Choice,
    stop: &AtomicBool,
) -> io::Result<()> {
    check(stop)?;
    source.rewind()?;
    let audio = source.take_audio();
    if audio.is_some() && choice.format != Format::Mp4 {
        return Err(io::Error::other("audio grant requires MP4"));
    }
    if out.metadata()?.len() != 0 || out.stream_position()? != 0 || source.encoded_len() > LIMIT {
        return Err(io::Error::other("invalid recording extent"));
    }
    let direct = source.direct_mp4();
    if direct && (audio.is_some() || choice.format != Format::Mp4 || choice.range.is_some()) {
        return Err(io::Error::other(
            "streamed MP4 requires unchanged full export",
        ));
    }
    if direct || (choice.format == Format::Webp && choice.range.is_none()) {
        let mut buf = [0; 65536];
        loop {
            check(stop)?;
            let n = source.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
        }
        return check(stop);
    }
    let fps = source.fps();
    let mut dec = image_webp::WebPDecoder::new(BufReader::new(source)).map_err(io::Error::other)?;
    let (w, h) = dec.dimensions();
    let duration = dec.loop_duration();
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
    let [start, end] = choice.range.unwrap_or([0, duration as u32]);
    if start >= end || u64::from(end) > duration {
        return Err(io::Error::other("invalid recording trim"));
    }
    let count = (w * h) as usize;
    let stride = if dec.has_alpha() { 4 } else { 3 };
    let working = count * stride + count * 4;
    let _lease =
        pixels::reserve(working).ok_or_else(|| io::Error::other("recording decoder budget"))?;
    dec.set_memory_limit(DECODER_MEMORY_LIMIT);
    let mut rgb = vec![0; count * stride];
    let size = [w as u16, h as u16];
    let mut sink = match choice.format {
        Format::Webp => Sink::Webp(Webp::start(out, size, LIMIT, stop)?),
        Format::Gif => Sink::Gif(Gif::start(out, size, LIMIT as usize, stop)?),
        Format::Mp4 => {
            let open = if audio.is_some() {
                Mp4::audio_on_disk
            } else {
                Mp4::on_disk
            };
            Sink::Mp4(open(out, LIMIT, [w, h], fps, stop).map_err(io::Error::other)?)
        }
    };
    let mut mp4_bgra = if choice.format == Format::Mp4 {
        let lease = pixels::reserve(count * 4)
            .ok_or_else(|| io::Error::other("recording conversion budget"))?;
        Some((vec![0u8; count * 4], lease))
    } else {
        None
    };
    let mut time = 0u32;
    for _ in 0..dec.num_frames() {
        check(stop)?;
        let ms = dec.read_frame(&mut rgb).map_err(io::Error::other)?;
        let next = time
            .checked_add(ms)
            .filter(|&t| ms > 0 && u64::from(t) <= duration)
            .ok_or_else(|| io::Error::other("invalid frame duration"))?;
        let (a, b) = (time.max(start), next.min(end));
        if a < b {
            let audio_slice = audio.as_ref().map(|t| t.slice(a, b)).transpose()?;
            sink = match (sink, mp4_bgra.as_mut()) {
                (Sink::Mp4(m), Some((buf, _))) => {
                    fill_bgra(&rgb, w as usize, stride, buf, stop)?;
                    Sink::append_mp4(
                        m,
                        buf,
                        a - start,
                        b - start,
                        fps,
                        stop,
                        audio_slice,
                        end - start,
                    )?
                }
                (sink, _) => {
                    let lease = pixels::reserve(count * 4)
                        .ok_or_else(|| io::Error::other("recording conversion budget"))?;
                    let mut bgra = vec![0u8; count * 4];
                    fill_bgra(&rgb, w as usize, stride, &mut bgra, stop)?;
                    sink.append(
                        Pixels::from_reserved(bgra, lease),
                        a - start,
                        b - start,
                        fps,
                        stop,
                        audio_slice,
                        end - start,
                    )?
                }
            };
        }
        time = next;
        if time >= end {
            break;
        }
    }
    if time < end {
        return Err(io::Error::other("incomplete recording timeline"));
    }
    sink.finish(stop)
}
