//! Create the bounded output stream and negotiate the video/audio tracks.
use super::*;
fn media(size: [u32; 2], fps: u32, output: bool, ceiling: u32) -> Result<IMFMediaType> {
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
                (size[0] * size[1] * fps / 8).clamp(500_000, ceiling),
            )?;
        }
        Ok(t)
    }
}
impl Mp4 {
    pub fn supports_direct_size(size: [u32; 2]) -> bool {
        let Some(padded) = even_extent(size) else {
            return false;
        };
        !padded.iter().any(|&n| !(48..=4096).contains(&n))
            && padded[0].div_ceil(16) * 16 * padded[1].div_ceil(16) * 16 <= 8_294_400
    }
    /// Leave headroom for MP4 indexing and VBR peaks over ten minutes.
    /// Quota is still enforced on every file write, not inferred from bitrate.
    pub fn recording_on_disk(
        file: &std::fs::File,
        limit: u64,
        size: [u32; 2],
        fps: u32,
        stop: &AtomicBool,
        with_audio: bool,
    ) -> Result<Self> {
        running(stop)?;
        let _runtime = Runtime::start()?;
        Self::configure(
            &disk::stream(file, limit)?,
            size,
            fps,
            stop,
            with_audio,
            3_000_000,
        )
    }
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
    pub(super) fn configured(
        destination: &IMFByteStream,
        size: [u32; 2],
        fps: u32,
        stop: &AtomicBool,
        with_audio: bool,
    ) -> Result<Self> {
        Self::configure(destination, size, fps, stop, with_audio, 24_000_000)
    }
    fn configure(
        destination: &IMFByteStream,
        size: [u32; 2],
        fps: u32,
        stop: &AtomicBool,
        with_audio: bool,
        ceiling: u32,
    ) -> Result<Self> {
        running(stop)?;
        if !matches!(fps, 15 | 30 | 60) || !Self::supports_direct_size(size) {
            return Err(invalid());
        }
        let padded = even_extent(size).ok_or_else(invalid)?;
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
            // Permit MF to negotiate hardware first; its software MFT remains
            // eligible. Never retry a partially written stream or change fps.
            if ceiling == 3_000_000 {
                attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            }
            let stage =
                |name: &'static str| move |e: Error| Error::new(e.code(), format!("{name}: {e}"));
            let writer = MFCreateSinkWriterFromURL(PCWSTR::null(), &stream, &attrs)
                .map_err(stage("create MP4 sink"))?;
            let track = writer
                .AddStream(&media(padded, fps, true, ceiling)?)
                .map_err(stage("add H264 stream"))?;
            writer
                .SetInputMediaType(track, &media(padded, fps, false, ceiling)?, None)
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
                pad: Vec::new(),
                fps: fps.into(),
                frames: 0,
                video_end_hns: 0,
                _lease: lease,
                _runtime: runtime,
            })
        }
    }
}
