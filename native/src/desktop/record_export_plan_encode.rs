//! Multi-segment speed/cut export pipeline and trimmed single-pass encoding
//! bridging `OutputTimelineMapper`, `render_edited_pcm`, and `Sink`.
use super::*;
use otter_core::record_timeline_mapper::OutputTimelineMapper;
use otter_runtime::record_audio_edit::render_edited_pcm;
use otter_runtime::record_session::audio::Track;

fn mapper_grid(format: Format) -> (u32, u32) {
    match format {
        Format::Gif => (20, 10),
        Format::Apng | Format::Webp => (16, 1),
        Format::Mp4 => (0, 1),
    }
}

struct DecoderBuffers {
    w: u32,
    h: u32,
    out_dim: [u32; 2],
    out_count: usize,
    stride: usize,
    rgb: Vec<u8>,
    full_scratch: Vec<u8>,
    _lease: crate::byte_budget::Lease,
}

impl DecoderBuffers {
    fn new(
        dec: &mut image_webp::WebPDecoder<BufReader<Recording>>,
        scale: ScalePreset,
    ) -> io::Result<Self> {
        let (w, h) = dec.dimensions();
        let out_dim = scale.target_size([w, h]);
        let count = (w * h) as usize;
        let out_count = (out_dim[0] * out_dim[1]) as usize;
        let stride = if dec.has_alpha() { 4 } else { 3 };
        let lease = pixels::reserve(count * stride + if out_dim != [w, h] { count * 4 } else { 0 })
            .ok_or_else(|| io::Error::other("recording decoder budget"))?;
        dec.set_memory_limit(DECODER_MEMORY_LIMIT);
        let full_scratch = if out_dim != [w, h] {
            vec![0u8; count * 4]
        } else {
            Vec::new()
        };
        Ok(Self {
            w,
            h,
            out_dim,
            out_count,
            stride,
            rgb: vec![0; count * stride],
            full_scratch,
            _lease: lease,
        })
    }

    fn to_pixels(&mut self, stop: &AtomicBool) -> io::Result<Pixels> {
        let lease = pixels::reserve(self.out_count * 4)
            .ok_or_else(|| io::Error::other("recording conversion budget"))?;
        let mut bgra = vec![0u8; self.out_count * 4];
        decode_scaled_bgra(
            &self.rgb,
            [self.w, self.h],
            self.stride,
            self.out_dim,
            &mut self.full_scratch,
            &mut bgra,
            stop,
        )?;
        Ok(Pixels::from_reserved(bgra, lease))
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn encode_trimmed(
    mut dec: image_webp::WebPDecoder<BufReader<Recording>>,
    out: &mut File,
    choice: Choice,
    audio: Option<Track>,
    fps: u32,
    duration: u64,
    stop: &AtomicBool,
) -> io::Result<()> {
    let [start, end] = choice.range.unwrap_or([0, duration as u32]);
    if start >= end || u64::from(end) > duration {
        return Err(io::Error::other("invalid recording trim"));
    }
    let mut bufs = DecoderBuffers::new(&mut dec, choice.scale)?;
    let mut sink = Sink::start(out, choice, bufs.out_dim, fps, stop, audio.is_some())?;
    let mut mp4_bgra = if choice.format == Format::Mp4 {
        let lease = pixels::reserve(bufs.out_count * 4)
            .ok_or_else(|| io::Error::other("recording conversion budget"))?;
        Some((vec![0u8; bufs.out_count * 4], lease))
    } else {
        None
    };
    let mut time = 0u32;
    for _ in 0..dec.num_frames() {
        check(stop)?;
        let ms = dec.read_frame(&mut bufs.rgb).map_err(io::Error::other)?;
        let next = time
            .checked_add(ms)
            .filter(|&t| ms > 0 && u64::from(t) <= duration)
            .ok_or_else(|| io::Error::other("invalid frame duration"))?;
        let (a, b) = (time.max(start), next.min(end));
        if a < b {
            let audio_slice = audio.as_ref().map(|t| t.slice(a, b)).transpose()?;
            sink = match (sink, mp4_bgra.as_mut()) {
                (Sink::Mp4(m), Some((buf, _))) => {
                    decode_scaled_bgra(
                        &bufs.rgb,
                        [bufs.w, bufs.h],
                        bufs.stride,
                        bufs.out_dim,
                        &mut bufs.full_scratch,
                        buf,
                        stop,
                    )?;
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
                    let px = bufs.to_pixels(stop)?;
                    sink.append(
                        px,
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

#[allow(clippy::too_many_arguments)]
pub(super) fn encode_planned(
    mut dec: image_webp::WebPDecoder<BufReader<Recording>>,
    out: &mut File,
    choice: Choice,
    plan: TimelinePlan,
    audio: Option<Track>,
    fps: u32,
    duration: u64,
    stop: &AtomicBool,
) -> io::Result<()> {
    check(stop)?;
    if !plan.is_valid_export() || plan.trim[0] >= plan.trim[1] || u64::from(plan.trim[1]) > duration
    {
        return Err(io::Error::other("invalid recording edit plan"));
    }
    let (min_step_ms, quant_ms) = mapper_grid(choice.format);
    let mut mapper = OutputTimelineMapper::<Pixels>::new(plan, min_step_ms, quant_ms)
        .ok_or_else(|| io::Error::other("empty recording timeline after edits"))?;
    let out_end_ms = mapper.target_duration_ms();
    let edited_pcm = match audio {
        Some(track) => {
            let pcm = render_edited_pcm(&track, &plan, out_end_ms, stop)?;
            drop(track);
            Some(pcm)
        }
        None => None,
    };
    let mut bufs = DecoderBuffers::new(&mut dec, choice.scale)?;
    let mut sink = Some(Sink::start(
        out,
        choice,
        bufs.out_dim,
        fps,
        stop,
        edited_pcm.is_some(),
    )?);
    let mut emit = |p: Pixels, from: u32, to: u32| -> io::Result<()> {
        if from >= to {
            return Ok(());
        }
        let cur = sink
            .take()
            .ok_or_else(|| io::Error::other("missing export sink"))?;
        let audio_slice = edited_pcm
            .as_ref()
            .map(|pcm| &pcm[from as usize * 96..to as usize * 96]);
        sink = Some(cur.append(p, from, to, fps, stop, audio_slice, out_end_ms)?);
        Ok(())
    };
    let mut time = 0u32;
    let end = plan.trim[1];
    for _ in 0..dec.num_frames() {
        check(stop)?;
        let ms = dec.read_frame(&mut bufs.rgb).map_err(io::Error::other)?;
        let next = time
            .checked_add(ms)
            .filter(|&t| ms > 0 && u64::from(t) <= duration)
            .ok_or_else(|| io::Error::other("invalid frame duration"))?;
        if mapper.projects(time, next) {
            let px = bufs.to_pixels(stop)?;
            mapper.push(time, next, px, &mut emit)?;
        }
        time = next;
        if time >= end {
            break;
        }
    }
    if time < end {
        return Err(io::Error::other("incomplete recording timeline"));
    }
    mapper.finish(&mut emit)?;
    drop(edited_pcm);
    sink.take()
        .ok_or_else(|| io::Error::other("missing export sink"))?
        .finish(stop)
}
