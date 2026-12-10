//! Media Foundation COM/MF lifetime guard, explicit vidcap enumeration,
//! `IMFSourceReader` format negotiation and ordered camera shutdown.
use crate::record_webcam_convert::{convert_square, WebcamFrame, WebcamPixelFormat};
use std::io;
use windows::{
    core::{HRESULT, PCWSTR},
    Win32::{
        Foundation::{S_FALSE, S_OK},
        Media::MediaFoundation::*,
        System::Com::*,
    },
};
use zeroize::Zeroizing;

const RPC_E_CHANGED_MODE_HR: HRESULT = HRESULT(0x8001_0106u32 as i32);
pub(super) const ALL_STREAMS: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
pub(super) const FIRST_VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

pub(super) struct ComMfGuard {
    own_com: bool,
}

impl ComMfGuard {
    pub(super) fn start() -> io::Result<Self> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            let own_com = if hr == S_OK || hr == S_FALSE {
                true
            } else if hr == RPC_E_CHANGED_MODE_HR {
                false
            } else {
                return Err(io::Error::other(windows::core::Error::from(hr)));
            };
            if let Err(err) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                if own_com {
                    CoUninitialize();
                }
                return Err(io::Error::other(err));
            }
            Ok(Self { own_com })
        }
    }
}

impl Drop for ComMfGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            if self.own_com {
                CoUninitialize();
            }
        }
    }
}

#[derive(Default)]
pub(super) struct DeviceList {
    pub(super) ptr: *mut Option<IMFActivate>,
    pub(super) count: u32,
}

impl Drop for DeviceList {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                for slot in std::slice::from_raw_parts_mut(self.ptr, self.count as usize) {
                    drop(slot.take());
                }
                CoTaskMemFree(Some(self.ptr.cast()));
            }
        }
    }
}

pub(super) unsafe fn read_attr_string(
    attrs: &IMFAttributes,
    key: &windows::core::GUID,
) -> Option<Zeroizing<Vec<u16>>> {
    let len = attrs.GetStringLength(key).ok()? as usize;
    if len > 32_767 {
        return None;
    }
    let mut buf = Zeroizing::new(vec![0u16; len + 1]);
    attrs.GetString(key, &mut buf, None).ok()?;
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    (end < buf.len()).then(|| {
        buf.truncate(end + 1);
        buf
    })
}

pub(super) unsafe fn enum_activates() -> io::Result<DeviceList> {
    let mut attrs = None;
    MFCreateAttributes(&mut attrs, 1).map_err(io::Error::other)?;
    let attrs = attrs.ok_or_else(|| io::Error::other("missing MF attributes"))?;
    attrs
        .SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )
        .map_err(io::Error::other)?;
    let mut list = DeviceList::default();
    MFEnumDeviceSources(&attrs, &mut list.ptr, &mut list.count).map_err(io::Error::other)?;
    Ok(list)
}

pub(super) struct ActiveSource {
    source: IMFMediaSource,
    pub(super) reader: Option<IMFSourceReader>,
}

impl Drop for ActiveSource {
    fn drop(&mut self) {
        unsafe {
            let _ = self.source.Shutdown();
        }
        let _ = self.reader.take();
    }
}

fn subtype_format(subtype: windows::core::GUID) -> Option<WebcamPixelFormat> {
    if subtype == MFVideoFormat_RGB32 {
        Some(WebcamPixelFormat::Rgb32)
    } else if subtype == MFVideoFormat_NV12 {
        Some(WebcamPixelFormat::Nv12)
    } else if subtype == MFVideoFormat_YUY2 {
        Some(WebcamPixelFormat::Yuy2)
    } else {
        None
    }
}

fn media_score(mt: &IMFMediaType) -> Option<i64> {
    unsafe {
        let fmt = subtype_format(mt.GetGUID(&MF_MT_SUBTYPE).ok()?)?;
        let sz = mt.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
        let (w, h) = ((sz >> 32) as i64, (sz & 0xFFFF_FFFF) as i64);
        if !(160..=1920).contains(&w) || !(120..=1080).contains(&h) {
            return None;
        }
        let fps = mt
            .GetUINT64(&MF_MT_FRAME_RATE)
            .map_or(30.0, |r| (r >> 32) as f32 / (r & 0xFFFF_FFFF).max(1) as f32);
        let fmt_bonus = match fmt {
            WebcamPixelFormat::Rgb32 => 500,
            WebcamPixelFormat::Nv12 => 300,
            WebcamPixelFormat::Yuy2 => 100,
        };
        Some(fmt_bonus + if fps >= 24.0 { 1000 } else { 0 } - (w - 640).abs() - (h - 480).abs())
    }
}

pub(super) unsafe fn open_reader(
    symbolic_link: &[u16],
    callback: &IMFSourceReaderCallback,
) -> io::Result<ActiveSource> {
    let mut attrs = None;
    MFCreateAttributes(&mut attrs, 2).map_err(io::Error::other)?;
    let attrs = attrs.ok_or_else(|| io::Error::other("missing camera attributes"))?;
    attrs
        .SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )
        .map_err(io::Error::other)?;
    attrs
        .SetString(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            PCWSTR(symbolic_link.as_ptr()),
        )
        .map_err(io::Error::other)?;
    let source = MFCreateDeviceSource(&attrs).map_err(io::Error::other)?;
    let mut active = ActiveSource {
        source,
        reader: None,
    };
    let mut cfg = None;
    MFCreateAttributes(&mut cfg, 3).map_err(io::Error::other)?;
    let cfg = cfg.ok_or_else(|| io::Error::other("missing reader attributes"))?;
    let _ = cfg.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
    cfg.SetUINT32(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, 1)
        .map_err(io::Error::other)?;
    cfg.SetUnknown(&MF_SOURCE_READER_ASYNC_CALLBACK, callback)
        .map_err(io::Error::other)?;
    active.reader =
        Some(MFCreateSourceReaderFromMediaSource(&active.source, &cfg).map_err(io::Error::other)?);
    let reader = active.reader.as_ref().unwrap();
    reader
        .SetStreamSelection(ALL_STREAMS, false)
        .map_err(io::Error::other)?;
    reader
        .SetStreamSelection(FIRST_VIDEO_STREAM, true)
        .map_err(io::Error::other)?;
    let best_mt = (0..64)
        .filter_map(|idx| reader.GetNativeMediaType(FIRST_VIDEO_STREAM, idx).ok())
        .filter_map(|mt| media_score(&mt).map(|s| (s, mt)))
        .max_by_key(|(s, _)| *s)
        .map(|(_, mt)| mt);
    if let Some(mt) = best_mt {
        reader
            .SetCurrentMediaType(FIRST_VIDEO_STREAM, None, &mt)
            .map_err(io::Error::other)?;
    } else {
        let req = MFCreateMediaType().map_err(io::Error::other)?;
        req.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(io::Error::other)?;
        req.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(io::Error::other)?;
        reader
            .SetCurrentMediaType(FIRST_VIDEO_STREAM, None, &req)
            .map_err(io::Error::other)?;
    }
    Ok(active)
}

pub(super) unsafe fn read_media_layout(
    mt: &IMFMediaType,
) -> io::Result<(WebcamPixelFormat, u32, u32, i32)> {
    let sub = mt.GetGUID(&MF_MT_SUBTYPE).map_err(io::Error::other)?;
    let fmt = subtype_format(sub).ok_or_else(|| io::Error::other("unsupported camera format"))?;
    let sz = mt.GetUINT64(&MF_MT_FRAME_SIZE).map_err(io::Error::other)?;
    let (w, h) = ((sz >> 32) as u32, (sz & 0xFFFF_FFFF) as u32);
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) {
        return Err(io::Error::other("invalid camera dimensions"));
    }
    let stride = match mt.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
        Ok(value) => value as i32,
        Err(_) => MFGetStrideForBitmapInfoHeader(sub.data1, w).map_err(io::Error::other)?,
    };
    Ok((fmt, w, h, stride))
}

pub(super) unsafe fn decode_sample(
    sample: &IMFSample,
    fmt: WebcamPixelFormat,
    w: u32,
    h: u32,
    stride: i32,
) -> io::Result<WebcamFrame> {
    let buf = sample
        .ConvertToContiguousBuffer()
        .map_err(io::Error::other)?;
    let (mut ptr, mut cur_len) = (std::ptr::null_mut(), 0u32);
    buf.Lock(&mut ptr, None, Some(&mut cur_len))
        .map_err(io::Error::other)?;
    let res = if ptr.is_null() {
        Err(io::Error::other("null webcam buffer"))
    } else {
        convert_square(
            fmt,
            std::slice::from_raw_parts(ptr, cur_len as usize),
            w,
            h,
            stride,
        )
    };
    let _ = buf.Unlock();
    res
}
