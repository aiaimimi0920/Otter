//! Silent H.264/MP4 on a caller-owned, seekable staging stream. No filename,
//! device lookup or audio activation. The caller publishes only after finish.
use crate::{
    anim_quantize::even_extent,
    live_mf::{encode::pixels, Runtime},
};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    core::{Error, Result, PCWSTR},
    Win32::{
        Foundation::{E_ABORT, E_INVALIDARG, E_OUTOFMEMORY},
        Media::MediaFoundation::*,
    },
};
#[cfg(test)]
#[path = "record_aac_extent_tests.rs"]
mod aac_extent;
#[path = "record_mp4_audio.rs"]
mod audio;
#[path = "record_mp4_disk.rs"]
mod disk;
#[cfg(test)]
#[path = "record_mf_mp4_tests.rs"]
mod tests;
pub struct Mp4 {
    writer: IMFSinkWriter,
    track: u32,
    audio: Option<audio::Stream>,
    size: [u32; 2],
    padded: [u32; 2],
    fps: i64,
    frames: i64,
    video_end_hns: i64,
    // Keep a conservative reservation for in-flight conversion surfaces. The
    // synchronous writer keeps its default throttling; never queue raw frames.
    _lease: crate::byte_budget::Lease,
    _runtime: Runtime,
}
fn invalid() -> Error {
    Error::from(E_INVALIDARG)
}
fn running(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Acquire) {
        Err(Error::from(E_ABORT))
    } else {
        Ok(())
    }
}
fn media(size: [u32; 2], fps: u32, output: bool) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(
            &MF_MT_SUBTYPE,
            if output {
                &MFVideoFormat_H264
            } else {
                &MFVideoFormat_NV12
            },
        )?;
        t.SetUINT64(
            &MF_MT_FRAME_SIZE,
            (u64::from(size[0]) << 32) | u64::from(size[1]),
        )?;
        t.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps) << 32) | 1)?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        for (id, v) in [
            (MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0),
            (MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0),
            (MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0),
            (MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_sRGB.0),
        ] {
            t.SetUINT32(&id, v as u32)?;
        }
        if output {
            t.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)?;
            t.SetUINT32(
                &MF_MT_AVG_BITRATE,
                (size[0] * size[1] * fps / 8).clamp(500_000, 24_000_000),
            )?;
        }
        Ok(t)
    }
}
impl Mp4 {
    /// The export owner retains the original exclusive file handle. MF gets
    /// only a quota-enforcing stream, never a path it can reopen or extend.
    pub fn on_disk(
        file: &std::fs::File,
        limit: u64,
        size: [u32; 2],
        fps: u32,
        stop: &AtomicBool,
    ) -> Result<Self> {
        running(stop)?;
        let _runtime = Runtime::start()?;
        let stream = disk::stream(file, limit)?;
        Self::start(&stream, size, fps, stop)
    }
    /// The stream must be empty, private, seekable and quota-controlled by its
    /// owner; never truncate or reopen a caller-selected destination here.
    pub fn start(
        destination: &IMFByteStream,
        size: [u32; 2],
        fps: u32,
        stop: &AtomicBool,
    ) -> Result<Self> {
        Self::configured(destination, size, fps, stop, false)
    }
    pub fn audio_on_disk(
        file: &std::fs::File,
        limit: u64,
        size: [u32; 2],
        fps: u32,
        stop: &AtomicBool,
    ) -> Result<Self> {
        running(stop)?;
        let _runtime = Runtime::start()?;
        Self::configured(&disk::stream(file, limit)?, size, fps, stop, true)
    }
    fn configured(
        destination: &IMFByteStream,
        size: [u32; 2],
        fps: u32,
        stop: &AtomicBool,
        with_audio: bool,
    ) -> Result<Self> {
        running(stop)?;
        let padded = even_extent(size).ok_or_else(invalid)?;
        if !matches!(fps, 15 | 30 | 60)
            || padded.iter().any(|&n| !(48..=4096).contains(&n))
            || padded[0].div_ceil(16) * 16 * padded[1].div_ceil(16) * 16 > 8_294_400
        {
            return Err(invalid());
        }
        let bytes = (padded[0] * padded[1]) as usize;
        let lease = crate::pixels::reserve(bytes * 12).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
        let runtime = Runtime::start()?;
        unsafe {
            let stream = destination.clone();
            let required = MFBYTESTREAM_IS_SEEKABLE | MFBYTESTREAM_IS_WRITABLE;
            if stream.GetCapabilities()? & required != required {
                return Err(Error::new(
                    E_INVALIDARG,
                    "MP4 staging stream must be writable and seekable",
                ));
            }
            if stream.GetLength()? != 0 || stream.GetCurrentPosition()? != 0 {
                return Err(invalid());
            }
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.ok_or_else(invalid)?;
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let stage =
                |name: &'static str| move |e: Error| Error::new(e.code(), format!("{name}: {e}"));
            let writer = MFCreateSinkWriterFromURL(PCWSTR::null(), &stream, &attrs)
                .map_err(stage("create MP4 sink"))?;
            let track = writer
                .AddStream(&media(padded, fps, true)?)
                .map_err(stage("add H264 stream"))?;
            writer
                .SetInputMediaType(track, &media(padded, fps, false)?, None)
                .map_err(stage("negotiate NV12 input"))?;
            let audio = with_audio
                .then(|| audio::Stream::new(&writer))
                .transpose()?;
            writer.BeginWriting().map_err(stage("begin MP4"))?;
            Ok(Self {
                writer,
                track,
                audio,
                size,
                padded,
                fps: fps.into(),
                frames: 0,
                video_end_hns: 0,
                _lease: lease,
                _runtime: runtime,
            })
        }
    }
    /// One frame per accepted presentation tick. Paused/dropped wall time is
    /// not inferred here. Derive both endpoints to avoid rounded-duration drift.
    pub fn frame(self, bgra: &[u8], stop: &AtomicBool) -> Result<Self> {
        self.frame_until(bgra, stop, i64::MAX)
    }
    pub fn frame_until(mut self, bgra: &[u8], stop: &AtomicBool, end_hns: i64) -> Result<Self> {
        running(stop)?;
        if self.frames >= self.fps * 3600
            || bgra.len() != (self.size[0] * self.size[1] * 4) as usize
        {
            return Err(invalid());
        }
        let mut pad = Vec::new();
        let input = if self.padded == self.size {
            bgra
        } else {
            let stride = self.padded[0] as usize * 4;
            let len = stride * self.padded[1] as usize;
            pad.try_reserve_exact(len)
                .map_err(|_| Error::from(E_OUTOFMEMORY))?;
            for y in 0..self.padded[1] as usize {
                running(stop)?;
                if y < self.size[1] as usize {
                    let row = self.size[0] as usize * 4;
                    pad.extend_from_slice(&bgra[y * row..(y + 1) * row]);
                    if self.size[0] != self.padded[0] {
                        pad.extend([0, 0, 0, 255]);
                    }
                } else {
                    for _ in 0..self.padded[0] {
                        pad.extend([0, 0, 0, 255]);
                    }
                }
            }
            &pad
        };
        let time = self.frames * 10_000_000 / self.fps;
        let next = ((self.frames + 1) * 10_000_000 / self.fps).min(end_hns);
        if next <= time || time != self.video_end_hns {
            return Err(invalid());
        }
        let sample = pixels::input(input, self.padded, time, stop)?;
        unsafe {
            sample.SetSampleDuration(next - time)?;
            running(stop)?;
            self.writer.WriteSample(self.track, &sample)?;
        }
        self.frames += 1;
        self.video_end_hns = next;
        Ok(self)
    }
    pub fn pcm(&mut self, data: &[u8], stop: &AtomicBool) -> Result<()> {
        self.audio
            .as_mut()
            .ok_or_else(invalid)?
            .write(&self.writer, data, stop)
    }
    pub fn finish(self, stop: &AtomicBool) -> Result<()> {
        running(stop)?;
        // Validate submitted media, not AAC packet duration (which may include padding).
        let expected_samples = ((self.video_end_hns * 48_000 + 5_000_000) / 10_000_000) as u64;
        if self.frames == 0
            || self
                .audio
                .as_ref()
                .is_some_and(|a| a.samples == 0 || a.samples != expected_samples)
        {
            return Err(invalid());
        }
        unsafe {
            self.writer.Finalize()?;
            // MPEG4 finalization closes its byte-stream view. Read back through
            // the staging owner's separate handle, never query the closed sink.
            running(stop)
        }
    }
}
