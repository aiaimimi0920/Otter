//! Bounded, private delete-on-close webcam overlay track for deferred foreground PiP composition
//! during editable recording export. Dropping `WebcamOverlayTrack` destroys its backing file.
use super::stage::Stage;
use crate::{pixels::Pixels, record_webp::Webp};
use otter_core::record_webcam_pip::PipStyle;
use std::{
    io::{self, BufWriter, Seek, SeekFrom},
    path::Path,
    sync::atomic::AtomicBool,
};

pub const MAX_WEBCAM_FRAMES: usize = 2_700;
pub const MAX_WEBCAM_STAMPS: usize = 10_800;
pub const MAX_WEBCAM_TRACK_BYTES: u64 = 128 * 1024 * 1024;
pub const MIN_WEBCAM_INTERVAL_MS: u32 = 66;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WebcamOverlayStamp {
    pub t_ms: u32,
    pub visible: bool,
    pub style: PipStyle,
    pub anchor_uv: (f32, f32),
    pub vu: u16,
    pub frame_idx: u32,
}

/// Private sealed webcam overlay artifact paired with per-timestamp PiP metadata.
pub struct WebcamOverlayTrack {
    stage: Stage,
    side: u32,
    stamps: Vec<WebcamOverlayStamp>,
}

impl WebcamOverlayTrack {
    pub fn side(&self) -> u32 {
        self.side
    }

    pub fn stamps(&self) -> &[WebcamOverlayStamp] {
        &self.stamps
    }

    pub fn is_empty(&self) -> bool {
        self.stamps.is_empty()
    }

    pub fn stamp_at(&self, t_ms: u32) -> Option<WebcamOverlayStamp> {
        if self.stamps.is_empty() {
            return None;
        }
        let idx = self.stamps.partition_point(|s| s.t_ms <= t_ms);
        let stamp = self.stamps[idx.checked_sub(1)?];
        stamp.visible.then_some(stamp)
    }

    pub fn rewind(&mut self) -> io::Result<()> {
        self.stage.seek(SeekFrom::Start(0)).map(|_| ())
    }

    pub fn buffered(&mut self) -> io::BufReader<&mut Stage> {
        io::BufReader::new(&mut self.stage)
    }
}

impl AsRef<Self> for WebcamOverlayTrack {
    fn as_ref(&self) -> &Self {
        self
    }
}

impl io::Read for WebcamOverlayTrack {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        io::Read::read(&mut self.stage, buf)
    }
}

impl Seek for WebcamOverlayTrack {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.stage.seek(pos)
    }
}

/// Incremental writer that captures up to 15 fps square webcam frames into a private `Stage`.
pub struct WebcamOverlayWriter<'a> {
    webp: Webp<'a, BufWriter<Stage>>,
    side: u32,
    stamps: Vec<WebcamOverlayStamp>,
    last_frame_ms: Option<u32>,
    last_cam_seq: u64,
    frame_count: u32,
}

impl<'a> WebcamOverlayWriter<'a> {
    pub fn start(directory: &Path, side: u32, stop: &'a AtomicBool) -> io::Result<Self> {
        let s = side.clamp(16, 512) as u16;
        let stage = Stage::create(directory, MAX_WEBCAM_TRACK_BYTES)?;
        let webp = Webp::start(
            BufWriter::with_capacity(32 << 10, stage),
            [s, s],
            MAX_WEBCAM_TRACK_BYTES,
            stop,
        )?;
        Ok(Self {
            webp,
            side: u32::from(s),
            stamps: Vec::new(),
            last_frame_ms: None,
            last_cam_seq: 0,
            frame_count: 0,
        })
    }

    /// A camera-off edge ends the previous hold without encoding a dummy frame.
    pub fn hide(&mut self, t_ms: u32) -> io::Result<()> {
        let Some(last) = self.stamps.last().copied().filter(|s| s.visible) else {
            return Ok(());
        };
        if t_ms < last.t_ms || self.stamps.len() >= MAX_WEBCAM_STAMPS {
            return Err(io::Error::other("invalid webcam hide stamp"));
        }
        self.stamps.push(WebcamOverlayStamp {
            t_ms,
            visible: false,
            ..last
        });
        Ok(())
    }

    pub fn push_owned(
        mut self,
        t_ms: u32,
        cam_seq: u64,
        frame_bgra: &[u8],
        side: u32,
        style: PipStyle,
        anchor_uv: (f32, f32),
        vu: u16,
    ) -> io::Result<Self> {
        if side == 0
            || u64::from(side)
                .checked_mul(u64::from(side))
                .and_then(|n| n.checked_mul(4))
                != Some(frame_bgra.len() as u64)
            || self.stamps.last().is_some_and(|s| t_ms < s.t_ms)
        {
            return Err(io::Error::other("invalid webcam overlay sample"));
        }
        let need_new_frame = self.stamps.last().is_none_or(|s| !s.visible)
            || (cam_seq != self.last_cam_seq
                && self
                    .last_frame_ms
                    .is_none_or(|prev| t_ms.saturating_sub(prev) >= MIN_WEBCAM_INTERVAL_MS));
        if need_new_frame {
            if self.frame_count >= MAX_WEBCAM_FRAMES as u32 {
                return Err(io::Error::other("webcam frame limit"));
            }
            let len = (self.side as usize) * (self.side as usize) * 4;
            let lease = crate::pixels::reserve(len)
                .ok_or_else(|| io::Error::other("webcam overlay budget"))?;
            let mut scaled = vec![0u8; len];
            scale_square_bgra(frame_bgra, side, &mut scaled, self.side);
            let px = Pixels::from_reserved(scaled, lease);
            // The stamp table owns timing. The private WebP only stores indexed samples.
            self.webp = self.webp.frame(px, 1)?;
            self.last_frame_ms = Some(t_ms);
            self.last_cam_seq = cam_seq;
            self.frame_count += 1;
        }
        let frame_idx = self.webp.encoded_frames() - 1;
        if self.stamps.last().is_some_and(|s| {
            s.visible
                && (s.frame_idx, s.style, s.anchor_uv, s.vu) == (frame_idx, style, anchor_uv, vu)
        }) {
            return Ok(self);
        }
        if self.stamps.len() >= MAX_WEBCAM_STAMPS {
            return Err(io::Error::other("webcam stamp limit"));
        }
        self.stamps.push(WebcamOverlayStamp {
            t_ms,
            visible: true,
            style,
            anchor_uv,
            vu,
            frame_idx,
        });
        Ok(self)
    }

    pub fn finish(self) -> io::Result<Option<WebcamOverlayTrack>> {
        if self.frame_count == 0 {
            return Ok(None);
        }
        let bw = self.webp.finish()?;
        let mut stage = bw.into_inner().map_err(|e| e.into_error())?;
        stage.seek(SeekFrom::Start(0))?;
        Ok(Some(WebcamOverlayTrack {
            stage,
            side: self.side,
            stamps: self.stamps,
        }))
    }
}

fn scale_square_bgra(src: &[u8], src_side: u32, dst: &mut [u8], dst_side: u32) {
    let ss = src_side as usize;
    let ds = dst_side as usize;
    if ss == 0 || ds == 0 || src.len() != ss * ss * 4 || dst.len() != ds * ds * 4 {
        return;
    }
    if ss == ds {
        dst.copy_from_slice(src);
        for px in dst.chunks_exact_mut(4) {
            px[3] = 255;
        }
        return;
    }
    for y in 0..ds {
        let sy = (y * ss / ds).min(ss - 1);
        for x in 0..ds {
            let sx = (x * ss / ds).min(ss - 1);
            let si = (sy * ss + sx) * 4;
            let di = (y * ds + x) * 4;
            dst[di..di + 3].copy_from_slice(&src[si..si + 3]);
            dst[di + 3] = 255;
        }
    }
}
