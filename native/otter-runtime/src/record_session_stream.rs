//! Both recording modes share admission, pause and cancellation. The direct
//! mode gives MF only the quota-bound private file, never the export path.
use super::{stage::Stage, *};
use crate::record_mf_mp4::Mp4;

pub(super) enum Stream<'a> {
    Editable(Webp<'a, io::BufWriter<Stage>>),
    Direct {
        encoder: Mp4,
        stage: Stage,
        end: u32,
    },
}
impl<'a> Stream<'a> {
    pub fn frame(self, frame: OpaqueFrame, duration: u32, stop: &AtomicBool) -> io::Result<Self> {
        Ok(match self {
            Self::Editable(w) => Self::Editable(w.frame_opaque(frame, duration)?),
            Self::Direct {
                encoder,
                stage,
                end,
            } => {
                let next = end
                    .checked_add(duration)
                    .ok_or_else(|| io::Error::other("MP4 timeline overflow"))?;
                let encoder = encoder
                    .silent_span(frame.as_bytes(), stop, end, next)
                    .map_err(io::Error::other)?;
                Self::Direct {
                    encoder,
                    stage,
                    end: next,
                }
            }
        })
    }
    pub fn finish(self, fps: u32, stop: &AtomicBool) -> io::Result<Recording> {
        match self {
            Self::Editable(w) => w
                .finish()?
                .into_inner()
                .map_err(|e| e.into_error())?
                .seal(fps),
            Self::Direct { encoder, stage, .. } => {
                encoder.finish(stop).map_err(io::Error::other)?;
                stage.seal_direct(fps)
            }
        }
    }
}
