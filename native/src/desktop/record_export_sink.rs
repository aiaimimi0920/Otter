//! Per-format recording encoder sink lifecycle.
use super::*;

pub(super) enum Sink<'a> {
    Webp(Webp<'a, &'a mut File>),
    Apng(Apng<'a, &'a mut File>),
    Gif(Gif<'a, &'a mut File>),
    Mp4(Mp4),
}

impl Sink<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn append_mp4(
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
        if audio.is_none() {
            return Ok(Self::Mp4(
                m.silent_span(p, stop, from, to).map_err(io::Error::other)?,
            ));
        }
        for tick in boundary(from)..boundary(to) {
            m = m
                .frame_until(p, stop, i64::from(end_ms) * 10_000)
                .map_err(io::Error::other)?;
            if let Some(data) = audio {
                let samples = (u64::from(tick + 1) * 48_000 / u64::from(fps))
                    .saturating_sub(u64::from(from) * 48);
                let next = (samples as usize * 2).min(data.len());
                m.pcm(&data[sent..next], stop).map_err(io::Error::other)?;
                sent = next;
            }
        }
        if let Some(data) = audio {
            m.pcm(&data[sent..], stop).map_err(io::Error::other)?;
        }
        Ok(Self::Mp4(m))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn append(
        self,
        p: Pixels,
        from: u32,
        to: u32,
        fps: u32,
        stop: &AtomicBool,
        audio: Option<&[u8]>,
        end_ms: u32,
    ) -> io::Result<Self> {
        let ticks = |rate: u32| (to * rate).div_ceil(1000) - (from * rate).div_ceil(1000);
        Ok(match self {
            Self::Webp(w) => Self::Webp(w.frame(p, to - from)?),
            Self::Apng(a) => Self::Apng(a.frame(p, to - from)?),
            Self::Gif(g) => {
                let n = ticks(100);
                Self::Gif(if n == 0 { g } else { g.frame(p, n as u16)? })
            }
            Self::Mp4(m) => return Self::append_mp4(m, &p, from, to, fps, stop, audio, end_ms),
        })
    }

    pub(super) fn finish(self, stop: &AtomicBool) -> io::Result<()> {
        match self {
            Self::Webp(w) => {
                w.finish()?;
            }
            Self::Apng(a) => {
                a.finish()?;
            }
            Self::Gif(g) => {
                g.finish()?;
            }
            Self::Mp4(m) => m.finish(stop).map_err(io::Error::other)?,
        }
        check(stop)
    }
}

impl<'a> Sink<'a> {
    pub(super) fn start(
        out: &'a mut File,
        choice: Choice,
        out_dim: [u32; 2],
        fps: u32,
        stop: &'a AtomicBool,
        with_audio: bool,
    ) -> io::Result<Self> {
        Ok(match choice.format {
            Format::Webp => Sink::Webp(Webp::start(
                out,
                [out_dim[0] as u16, out_dim[1] as u16],
                LIMIT,
                stop,
            )?),
            Format::Apng => Sink::Apng(Apng::start(
                out,
                [out_dim[0] as u16, out_dim[1] as u16],
                LIMIT,
                stop,
            )?),
            Format::Gif => Sink::Gif(Gif::start(
                out,
                [out_dim[0] as u16, out_dim[1] as u16],
                LIMIT as usize,
                stop,
            )?),
            Format::Mp4 => Sink::Mp4(
                (if with_audio {
                    Mp4::audio_on_disk
                } else {
                    Mp4::on_disk
                })(out, LIMIT, out_dim, fps, stop)
                .map_err(io::Error::other)?,
            ),
        })
    }
}
