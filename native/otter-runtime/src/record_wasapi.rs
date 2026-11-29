//! One shared-mode WASAPI client, activated only by an explicit source grant.
//! The worker owns its COM apartment and stops the stream before releasing it.
use super::{Device, Source};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::Win32::{
    Media::Audio::*,
    System::{Com::*, Performance::*},
};
fn err(e: windows::core::Error) -> io::Error {
    io::Error::other(format!("WASAPI: {e}"))
}
pub fn now() -> io::Result<u64> {
    unsafe {
        let (mut count, mut freq) = (0, 0);
        QueryPerformanceFrequency(&mut freq).map_err(err)?;
        QueryPerformanceCounter(&mut count).map_err(err)?;
        u64::try_from(i128::from(count) * 10_000_000 / i128::from(freq)).map_err(io::Error::other)
    }
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Client {
    reader: IAudioCaptureClient,
    client: IAudioClient,
    running: bool,
    first: bool,
    _apt: Apartment,
}
pub(super) fn open(source: Source) -> io::Result<Box<dyn Device>> {
    let (flow, extra) = match source {
        Source::Silent => return Err(io::Error::other("no endpoint for silent recording")),
        Source::Microphone => (eCapture, 0),
        Source::Loopback => (eRender, AUDCLNT_STREAMFLAGS_LOOPBACK),
    };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(err)?;
        let apt = Apartment;
        let devices: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER).map_err(err)?;
        let endpoint = devices
            .GetDefaultAudioEndpoint(flow, eConsole)
            .map_err(err)?;
        let client: IAudioClient = endpoint.Activate(CLSCTX_INPROC_SERVER, None).map_err(err)?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: 48000,
            nAvgBytesPerSec: 96000,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                extra
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
                    | AUDCLNT_STREAMFLAGS_NOPERSIST,
                20_000_000,
                0,
                &format,
                None,
            )
            .map_err(err)?;
        let reader = client.GetService().map_err(err)?;
        Ok(Box::new(Client {
            reader,
            client,
            running: false,
            first: true,
            _apt: apt,
        }))
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        if self.running {
            let _ = unsafe { self.client.Stop() };
        }
    }
}
impl Device for Client {
    fn start(&mut self) -> io::Result<()> {
        unsafe { self.client.Start() }.map_err(err)?;
        self.running = true;
        self.first = true;
        Ok(())
    }
    fn stop(&mut self) -> io::Result<()> {
        unsafe { self.client.Stop() }.map_err(err)?;
        self.running = false;
        Ok(())
    }
    fn reset(&mut self) -> io::Result<()> {
        unsafe { self.client.Reset() }.map_err(err)
    }
    fn drain(
        &mut self,
        packet: &mut dyn FnMut(u64, &[u8]) -> io::Result<()>,
        cancel: &AtomicBool,
    ) -> io::Result<()> {
        unsafe {
            for _ in 0..512 {
                if cancel.load(Ordering::Acquire) {
                    return Err(io::Error::other("audio cancelled"));
                }
                if self.reader.GetNextPacketSize().map_err(err)? == 0 {
                    return Ok(());
                }
                let (mut ptr, mut n, mut flags, mut stamp) = (std::ptr::null_mut(), 0, 0, 0);
                self.reader
                    .GetBuffer(&mut ptr, &mut n, &mut flags, None, Some(&mut stamp))
                    .map_err(err)?;
                let res = (|| {
                    if n == 0
                        || n > 96_000
                        || flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0
                        || (!self.first
                            && flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0)
                    {
                        return Err(io::Error::other("invalid/discontinuous audio clock"));
                    }
                    if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                        let zeros = [0; 2048];
                        for offset in (0..n).step_by(1024) {
                            packet(
                                stamp + u64::from(offset) * 10_000_000 / 48_000,
                                &zeros[..(n - offset).min(1024) as usize * 2],
                            )?;
                        }
                    } else {
                        if ptr.is_null() {
                            return Err(io::Error::other("missing endpoint PCM"));
                        }
                        packet(stamp, std::slice::from_raw_parts(ptr, n as usize * 2))?;
                    }
                    Ok(())
                })();
                self.reader.ReleaseBuffer(n).map_err(err)?;
                res?;
                self.first = false;
            }
            Err(io::Error::other("audio packet backlog exceeded"))
        }
    }
}
