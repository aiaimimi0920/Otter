//! No desktop capture or input injection. Click-equivalent messages target
//! a hidden dialog; published files are freshly generated inside our fixture.
use super::*;
use crate::desktop::export_image_autosave::archive_file::Staged;
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};
use windows::Win32::{Graphics::Imaging::*, Media::MediaFoundation::*, System::Com::*};
struct Dir(PathBuf, Vec<fs::File>);
impl Dir {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let pins = crate::install_file_leases::shared_directories(root).unwrap();
        let p = root.join(format!("record-export-{:?}", unsafe {
            CoCreateGuid().unwrap()
        }));
        fs::create_dir(&p).unwrap();
        Self(p, pins)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        assert!(!self.1.is_empty());
        if !std::thread::panicking() {
            fs::remove_dir(&self.0).unwrap();
        }
    }
}
fn movie(d: &Dir, stop: &AtomicBool) -> Recording {
    let s = Session::start(&d.0, [63, 61], 30, 400, 65536, 0, stop).unwrap();
    let s = s
        .tick(0, || Ok([1, 12, 33, 255].repeat(63 * 61).into()))
        .unwrap();
    s.tick(100, || Ok([22, 77, 88, 255].repeat(63 * 61).into()))
        .unwrap()
        .finish(300)
        .unwrap()
}
unsafe fn click(id: u16) -> Option<Choice> {
    let s = State::new();
    let h = CreateDialogIndirectParamW(
        None,
        template().as_ptr().cast(),
        None,
        Some(proc),
        LPARAM(&s as *const _ as isize),
    )
    .unwrap();
    let _win = crate::desktop::Window(h);
    assert!(!IsWindowVisible(h).as_bool());
    let mut affinity = 0;
    GetWindowDisplayAffinity(h, &mut affinity).unwrap();
    assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
    let child = GetDlgItem(Some(h), i32::from(id)).unwrap();
    SendMessageW(
        h,
        WM_COMMAND,
        Some(WPARAM(id.into())),
        Some(LPARAM(child.0 as isize)),
    );
    s.choice.get()
}
unsafe fn inspect_gif(path: &Path) {
    let mut b = fs::read(path).unwrap();
    assert_eq!(&b[..6], b"GIF89a");
    let wic: IWICImagingFactory =
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
    let stream = wic.CreateStream().unwrap();
    stream.InitializeFromMemory(&b).unwrap();
    let dec = wic
        .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
        .unwrap();
    assert_eq!(dec.GetFrameCount().unwrap(), 2);
    for (i, p) in [[1, 12, 33, 255], [22, 77, 88, 255]]
        .into_iter()
        .enumerate()
    {
        let frame = dec.GetFrame(i as u32).unwrap();
        let src = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &frame).unwrap();
        let mut dst = vec![0; 63 * 61 * 4];
        src.CopyPixels(std::ptr::null(), 63 * 4, &mut dst).unwrap();
        assert_eq!(&dst[..4], &p);
    }
    drop(dec);
    drop(stream);
    b.clear();
}
unsafe fn inspect_mp4(path: &Path) {
    let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).unwrap();
    let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let t = reader.GetNativeMediaType(v, 0).unwrap();
    assert_eq!(t.GetGUID(&MF_MT_SUBTYPE).unwrap(), MFVideoFormat_H264);
    assert_eq!(t.GetUINT64(&MF_MT_FRAME_SIZE).unwrap(), (64 << 32) | 62);
    assert_eq!(
        reader
            .GetNativeMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0)
            .unwrap_err()
            .code(),
        MF_E_INVALIDSTREAMNUMBER
    );
    let mut samples = 0;
    for _ in 0..16 {
        let mut flags = 0;
        let mut s = None;
        reader
            .ReadSample(v, 0, None, Some(&mut flags), None, Some(&mut s))
            .unwrap();
        if s.is_some() {
            samples += 1;
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
    }
    assert_eq!(samples, 9);
}
#[test]
fn protected_format_buttons_publish_matching_decodable_files_without_overwrite() {
    let d = Dir::new();
    let stop = AtomicBool::new(false);
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        struct Runtime;
        impl Drop for Runtime {
            fn drop(&mut self) {
                unsafe {
                    MFShutdown().unwrap();
                    CoUninitialize()
                }
            }
        }
        let _runtime = Runtime;
        assert!(click(2).is_none());
        for (id, fmt, _) in FORMATS {
            let c = click(id).unwrap();
            assert_eq!(c.format, fmt);
            let movie = movie(&d, &stop);
            let leases = crate::install_file_leases::directories(&d.0, |_, _| Ok(())).unwrap();
            let old = d.0.join(format!("Recording.{}", fmt.extension()));
            fs::write(&old, b"previous").unwrap();
            Staged::prepare_recording(leases.last().unwrap(), movie, c, &stop)
                .unwrap()
                .commit_recording()
                .unwrap();
            assert_eq!(fs::read(&old).unwrap(), b"previous");
            let out = fs::read_dir(&d.0)
                .unwrap()
                .map(|e| e.unwrap().path())
                .find(|p| p != &old)
                .unwrap();
            assert_eq!(out.extension().unwrap(), fmt.extension());
            match fmt {
                Format::Webp => {
                    let dec =
                        image_webp::WebPDecoder::new(Cursor::new(fs::read(&out).unwrap())).unwrap();
                    assert_eq!((dec.loop_duration(), dec.num_frames()), (300, 2));
                }
                Format::Gif => inspect_gif(&out),
                Format::Mp4 => inspect_mp4(&out),
            }
            fs::remove_file(out).unwrap();
            fs::remove_file(old).unwrap();
        }
    }
}
#[test]
fn cancelled_format_export_never_returns_publishable_stage() {
    let d = Dir::new();
    for (_, fmt, _) in FORMATS {
        let m = movie(&d, &AtomicBool::new(false));
        let dirs = crate::install_file_leases::directories(&d.0, |_, _| Ok(())).unwrap();
        assert!(Staged::prepare_recording(
            dirs.last().unwrap(),
            m,
            Choice::full(fmt),
            &AtomicBool::new(true)
        )
        .is_err());
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 0);
    }
}
