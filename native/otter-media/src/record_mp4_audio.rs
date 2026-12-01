//! Audio stream of an already-authorized MP4. No device APIs: timestamps
//! derive from cumulative mono PCM samples and start at the trim origin.
use super::*;
pub(super) struct Stream {
    id: u32,
    pub(super) samples: u64,
}
#[cfg(test)]
mod tests {
    use super::*;
    use windows::Storage::Streams::InMemoryRandomAccessStream;
    #[test]
    fn audio_sink_rejects_partial_pcm_and_cancel_after_interleaved_samples() {
        unsafe {
            let _mf = Runtime::start().unwrap();
            let stop = AtomicBool::new(false);
            let dest = MFCreateMFByteStreamOnStreamEx(&InMemoryRandomAccessStream::new().unwrap())
                .unwrap();
            let mut m = Mp4::configured(&dest, [64, 64], 30, &stop, true).unwrap();
            assert!(m.pcm(&[0], &stop).is_err());
            assert_eq!(m.audio.as_ref().unwrap().samples, 0);
            m = m.frame(&[1, 2, 3, 255].repeat(4096), &stop).unwrap();
            m.pcm(&[0; 3200], &stop).unwrap();
            assert_eq!(m.audio.as_ref().unwrap().samples, 1600);
            stop.store(true, Ordering::Release);
            assert_eq!(m.pcm(&[0; 16], &stop).unwrap_err().code(), E_ABORT);
            assert_eq!(m.audio.as_ref().unwrap().samples, 1600);
            assert_eq!(m.finish(&stop).unwrap_err().code(), E_ABORT);
        }
    }
    #[test]
    fn silent_sink_refuses_pcm_even_after_first_video_frame() {
        unsafe {
            let _mf = Runtime::start().unwrap();
            let stop = AtomicBool::new(false);
            let dest = MFCreateMFByteStreamOnStreamEx(&InMemoryRandomAccessStream::new().unwrap())
                .unwrap();
            let mut m = Mp4::configured(&dest, [64, 64], 30, &stop, false)
                .unwrap()
                .frame(&[1, 2, 3, 255].repeat(4096), &stop)
                .unwrap();
            assert_eq!(m.pcm(&[0; 96], &stop).unwrap_err().code(), E_INVALIDARG);
            m.finish(&stop).unwrap();
        }
    }
}
impl Stream {
    pub(super) unsafe fn new(writer: &IMFSinkWriter) -> Result<Self> {
        let media = |output| -> Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            t.SetGUID(
                &MF_MT_SUBTYPE,
                if output {
                    &MFAudioFormat_AAC
                } else {
                    &MFAudioFormat_PCM
                },
            )?;
            t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1)?;
            t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000)?;
            t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            t.SetUINT32(
                &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                if output { 12000 } else { 96000 },
            )?;
            if !output {
                t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2)?;
            }
            Ok(t)
        };
        let id = writer.AddStream(&media(true)?)?;
        writer.SetInputMediaType(id, &media(false)?, None)?;
        Ok(Self { id, samples: 0 })
    }
    pub(super) fn write(
        &mut self,
        writer: &IMFSinkWriter,
        data: &[u8],
        stop: &AtomicBool,
    ) -> Result<()> {
        if data.len() % 2 != 0 || self.samples + data.len() as u64 / 2 > 600 * 48000 {
            return Err(invalid());
        }
        for part in data.chunks(2048) {
            running(stop)?;
            unsafe {
                let buf = MFCreateMemoryBuffer(part.len() as u32)?;
                let mut dst = std::ptr::null_mut();
                buf.Lock(&mut dst, None, None)?;
                std::ptr::copy_nonoverlapping(part.as_ptr(), dst, part.len());
                buf.Unlock()?;
                buf.SetCurrentLength(part.len() as u32)?;
                let s = MFCreateSample()?;
                s.AddBuffer(&buf)?;
                let time = |n: u64| (n * 10_000_000 / 48000) as i64;
                let end = self.samples + part.len() as u64 / 2;
                s.SetSampleTime(time(self.samples))?;
                s.SetSampleDuration(time(end) - time(self.samples))?;
                writer.WriteSample(self.id, &s)?;
                self.samples = end;
            }
        }
        Ok(())
    }
}
