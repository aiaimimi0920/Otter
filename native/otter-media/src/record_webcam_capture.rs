//! Explicit opt-in Media Foundation webcam enumerator & dedicated MTA capture thread.
//! Never enumerates or touches UVC devices unless explicitly requested; symbolic links
//! remain in memory. An outstanding async sample never blocks the HUD or stop signal.
#[path = "record_webcam_mf.rs"]
mod mf;

use crate::record_webcam_convert::LatestWebcamFrame;
use mf::{
    decode_sample, enum_activates, open_reader, read_attr_string, read_media_layout, ComMfGuard,
    FIRST_VIDEO_STREAM,
};
use std::{
    fmt, io,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::{self, Thread},
    time::{Duration, Instant},
};
use windows::{
    core::{implement, Interface, Ref, HRESULT},
    Win32::Media::MediaFoundation::{
        IMFAttributes, IMFMediaEvent, IMFSample, IMFSourceReaderCallback,
        IMFSourceReaderCallback_Impl, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
        MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
        MF_SOURCE_READERF_ERROR,
    },
};
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct WebcamDeviceInfo {
    pub index: usize,
    pub friendly_name: String,
    symbolic_link: Zeroizing<Vec<u16>>,
}

impl WebcamDeviceInfo {
    pub fn same_device(&self, other: &Self) -> bool {
        self.symbolic_link == other.symbolic_link
    }
}

impl fmt::Debug for WebcamDeviceInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebcamDeviceInfo")
            .field("index", &self.index)
            .field("friendly_name", &self.friendly_name)
            .field("symbolic_link", &"<redacted>")
            .finish()
    }
}

/// Only the first opt-in may default to the first camera. Once selected, a
/// missing identity requires a new explicit choice, never index/name fallback.
pub fn preferred_video_device(
    devices: Vec<WebcamDeviceInfo>,
    previous: Option<&WebcamDeviceInfo>,
) -> Option<WebcamDeviceInfo> {
    devices
        .into_iter()
        .find(|device| previous.is_none_or(|selected| selected.same_device(device)))
}

pub fn list_video_devices() -> io::Result<Vec<WebcamDeviceInfo>> {
    let _guard = ComMfGuard::start()?;
    unsafe {
        let list = enum_activates()?;
        if list.ptr.is_null() || list.count == 0 {
            return Ok(Vec::new());
        }
        let slice = std::slice::from_raw_parts(list.ptr, list.count as usize);
        let mut out = Vec::with_capacity(slice.len().min(32));
        for (index, slot) in slice.iter().take(32).enumerate() {
            let Some(act) = slot.as_ref() else {
                continue;
            };
            let attrs: IMFAttributes = act.cast().map_err(io::Error::other)?;
            let friendly_name = read_attr_string(&attrs, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                .map(|name| String::from_utf16_lossy(&name[..name.len() - 1]))
                .unwrap_or_else(|| format!("Camera {}", index + 1));
            let Some(symbolic_link) = read_attr_string(
                &attrs,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            )
            .filter(|link| link.len() > 1) else {
                continue;
            };
            out.push(WebcamDeviceInfo {
                index,
                friendly_name,
                symbolic_link,
            });
        }
        Ok(out)
    }
}

pub struct WebcamSession {
    stop: Arc<AtomicBool>,
    latest: Arc<LatestWebcamFrame>,
    thread: Thread,
}

type Layout = (
    crate::record_webcam_convert::WebcamPixelFormat,
    u32,
    u32,
    i32,
);

#[implement(IMFSourceReaderCallback)]
struct SampleCallback {
    done: mpsc::SyncSender<u32>,
    layout: Arc<Mutex<Option<Layout>>>,
    latest: Arc<LatestWebcamFrame>,
    stop: Arc<AtomicBool>,
    worker: Thread,
}

impl IMFSourceReaderCallback_Impl for SampleCallback_Impl {
    fn OnReadSample(
        &self,
        status: HRESULT,
        _: u32,
        flags: u32,
        _: i64,
        sample: Ref<'_, IMFSample>,
    ) -> windows::core::Result<()> {
        let changed = flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0;
        let decode = !changed && !self.stop.load(Ordering::Acquire);
        let failed = status.is_err()
            || flags & FAILED_SAMPLE != 0
            || (decode && self.decode(sample.as_ref()).is_err());
        if failed {
            self.latest.disconnect_if_running(&self.stop);
        }
        let _ = self
            .done
            .try_send(if failed { flags | FAILED_SAMPLE } else { flags });
        self.worker.unpark();
        Ok(())
    }

    fn OnFlush(&self, _: u32) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnEvent(&self, _: u32, _: Ref<'_, IMFMediaEvent>) -> windows::core::Result<()> {
        Ok(())
    }
}

impl SampleCallback {
    fn decode(&self, sample: Option<&IMFSample>) -> io::Result<()> {
        if let Some(sample) = sample {
            let (fmt, w, h, stride) = self.layout.lock().unwrap().unwrap();
            let frame = unsafe { decode_sample(sample, fmt, w, h, stride)? };
            self.latest.publish_if_running(frame, &self.stop);
        }
        Ok(())
    }
}

// A misbehaving driver may stick in activation/shutdown. Never join it on the
// message thread or open a second camera until the previous driver retires.
static DRIVER: Mutex<()> = Mutex::new(());
const FAILED_SAMPLE: u32 = (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32;

impl WebcamSession {
    pub fn start(device: WebcamDeviceInfo, latest: Arc<LatestWebcamFrame>) -> io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let latest_bg = latest.clone();
        latest.set_active(true);
        let thread = thread::Builder::new()
            .name("otter-webcam".into())
            .spawn(move || {
                let result = run(device, &latest_bg, &stop_bg);
                if result.is_err() {
                    latest_bg.disconnect_if_running(&stop_bg);
                }
            })
            .inspect_err(|_| latest.set_active(false))?;
        Ok(Self {
            stop,
            latest,
            thread: thread.thread().clone(),
        })
    }
}

fn run(
    device: WebcamDeviceInfo,
    latest: &Arc<LatestWebcamFrame>,
    stop: &Arc<AtomicBool>,
) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_millis(750);
    let _exclusive = loop {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        match DRIVER.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::WouldBlock) if Instant::now() < deadline => {
                thread::park_timeout(Duration::from_millis(10));
            }
            Err(_) => return Err(io::Error::other("camera still retiring")),
        }
    };
    let _mf = ComMfGuard::start()?;
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    let (done, completed) = mpsc::sync_channel(1);
    let layout = Arc::new(Mutex::new(None));
    let callback: IMFSourceReaderCallback = SampleCallback {
        done,
        layout: layout.clone(),
        latest: latest.clone(),
        stop: stop.clone(),
        worker: thread::current(),
    }
    .into();
    unsafe {
        let active = open_reader(&device.symbolic_link, &callback)?;
        let reader = active.reader.as_ref().unwrap();
        let update_layout = || -> io::Result<()> {
            let mt = reader
                .GetCurrentMediaType(FIRST_VIDEO_STREAM)
                .map_err(io::Error::other)?;
            *layout.lock().unwrap() = Some(read_media_layout(&mt)?);
            Ok(())
        };
        update_layout()?;
        while !stop.load(Ordering::Acquire) {
            reader
                .ReadSample(FIRST_VIDEO_STREAM, 0, None, None, None, None)
                .map_err(io::Error::other)?;
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                if stop.load(Ordering::Acquire) {
                    return Ok(());
                }
                match completed.try_recv() {
                    Ok(flags) => {
                        if flags & FAILED_SAMPLE != 0 {
                            return Err(io::Error::other("camera disconnected"));
                        }
                        if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                            update_layout()?;
                        }
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        let wait = deadline.saturating_duration_since(Instant::now());
                        if wait.is_zero() {
                            latest.disconnect_if_running(stop);
                            return Err(io::Error::new(
                                io::ErrorKind::TimedOut,
                                "camera stopped delivering samples",
                            ));
                        }
                        thread::park_timeout(wait);
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        return Err(io::Error::other("camera callback closed"))
                    }
                }
            }
        }
    }
    Ok(())
}

impl Drop for WebcamSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.latest.set_active(false);
        self.latest.clear();
        self.thread.unpark();
    }
}

#[cfg(test)]
#[path = "record_webcam_capture_tests.rs"]
mod tests;
