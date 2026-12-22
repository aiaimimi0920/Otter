//! Decode the sealed PiP sequentially. Only the current full-resolution sample is retained;
//! a preview keeps at most the same bounded number of samples as its screen track.
use otter_core::{
    record_timeline_edits::Piece,
    record_webcam_pip::{composite_edited_pip, PipEdit, PipPlacement},
};
use otter_runtime::{
    pixels::{self, Pixels},
    record_session::webcam_track::{WebcamOverlayStamp, WebcamOverlayTrack},
};
use std::{
    io::{self, BufReader, Read, Seek},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone)]
pub(super) struct Sample {
    stamp: WebcamOverlayStamp,
    side: u32,
    pixels: Pixels,
}
impl Sample {
    pub(super) fn paint(
        &self,
        output: &mut [u8],
        canvas: [u32; 2],
        export: [u32; 2],
        zoom: f32,
        edit: PipEdit,
    ) -> Option<PipPlacement> {
        let s = self.stamp;
        composite_edited_pip(
            output,
            canvas,
            export,
            (&self.pixels, self.side),
            s.style,
            s.anchor_uv,
            s.vu,
            zoom,
            edit,
        )
    }
}

pub(super) struct Playback<R: Read + Seek> {
    decoder: image_webp::WebPDecoder<BufReader<R>>,
    stamps: Vec<WebcamOverlayStamp>,
    pieces: Vec<Piece>,
    current: Option<Sample>,
    next: u32,
}

impl<R: Read + Seek + AsRef<WebcamOverlayTrack>> Playback<R> {
    pub(super) fn new(mut track: R, pieces: Vec<Piece>) -> io::Result<Self> {
        track.rewind()?;
        let stamps = track.as_ref().stamps().to_vec();
        let side = track.as_ref().side();
        let mut decoder =
            image_webp::WebPDecoder::new(BufReader::new(track)).map_err(io::Error::other)?;
        if decoder.dimensions() != (side, side)
            || !(16..=512).contains(&side)
            || stamps
                .last()
                .is_none_or(|s| s.frame_idx + 1 != decoder.num_frames())
        {
            return Err(io::Error::other("invalid private webcam track"));
        }
        decoder.set_memory_limit(16 << 20);
        Ok(Self {
            decoder,
            stamps,
            pieces,
            current: None,
            next: 0,
        })
    }

    pub(super) fn at(&mut self, t_ms: u32, stop: &AtomicBool) -> io::Result<Option<Sample>> {
        let source = source_time(&self.pieces, t_ms);
        let Some(i) = self
            .stamps
            .partition_point(|s| s.t_ms <= source)
            .checked_sub(1)
        else {
            return Ok(None);
        };
        let stamp = self.stamps[i];
        if !stamp.visible {
            return Ok(None);
        }
        if self.next <= stamp.frame_idx {
            let side = self.decoder.dimensions().0;
            let stride = if self.decoder.has_alpha() { 4 } else { 3 };
            let count = (side * side) as usize;
            let _rgb = pixels::reserve(count * stride)
                .ok_or_else(|| io::Error::other("webcam decode budget"))?;
            let mut rgb = vec![0; count * stride];
            while self.next <= stamp.frame_idx {
                if stop.load(Ordering::Acquire) {
                    return Err(io::Error::other("webcam playback cancelled"));
                }
                self.decoder
                    .read_frame(&mut rgb)
                    .map_err(io::Error::other)?;
                self.next += 1;
            }
            let lease = pixels::reserve(count * 4)
                .ok_or_else(|| io::Error::other("webcam frame budget"))?;
            let mut bgra = Vec::with_capacity(count * 4);
            for p in rgb.chunks_exact(stride) {
                bgra.extend_from_slice(&[p[2], p[1], p[0], 255]);
            }
            self.current = Some(Sample {
                stamp,
                side,
                pixels: Pixels::from_reserved(bgra, lease),
            });
        }
        let mut sample = self
            .current
            .clone()
            .ok_or_else(|| io::Error::other("missing webcam frame"))?;
        if sample.stamp.frame_idx != stamp.frame_idx {
            return Err(io::Error::other("non-monotonic webcam playback"));
        }
        sample.stamp = stamp;
        Ok(Some(sample))
    }
}

// Match the timeline mapper's exact eighth-millisecond units, including cuts at the boundary.
fn source_time(pieces: &[Piece], t_ms: u32) -> u32 {
    let mut remaining = u64::from(t_ms) * 8;
    for p in pieces {
        let Some(factor) = p.factor else { continue };
        if remaining < p.output_eighths() {
            return p.src_start + (remaining * u64::from(factor) / 8) as u32;
        }
        remaining -= p.output_eighths();
    }
    pieces
        .iter()
        .rev()
        .find(|p| p.factor.is_some())
        .map_or(t_ms, |p| p.src_end.saturating_sub(1))
}
