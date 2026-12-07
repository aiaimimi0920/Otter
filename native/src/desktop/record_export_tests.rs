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
#[path = "record_audio_export_tests.rs"]
mod audio;
#[path = "record_cadence_tests.rs"]
mod cadence;
#[path = "private_export_process.rs"]
mod private_export_process;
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
unsafe fn click(id: u16, d: &Dir, span: Option<[&str; 2]>) -> Option<Choice> {
    click_with(id, d, span, false)
}
unsafe fn click_with(id: u16, d: &Dir, span: Option<[&str; 2]>, sound: bool) -> Option<Choice> {
    let stop = AtomicBool::new(false);
    let recording = movie(d, &stop)
        .with_audio(sound.then(otter_runtime::record_session::audio::fixture::tones));
    let (source, p) = preview::prepare(recording, &stop).unwrap();
    drop(source);
    assert_eq!(&p.at(0).pixels[..4], &[1, 12, 33, 255]);
    assert_eq!(&p.at(100).pixels[..4], &[22, 77, 88, 255]);
    let s = State::new(p);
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
    if let Some([a, b]) = span {
        SetDlgItemTextW(h, 32, &HSTRING::from(a)).unwrap();
        SetDlgItemTextW(h, 34, &HSTRING::from(b)).unwrap();
    }
    let child = GetDlgItem(Some(h), i32::from(id)).unwrap();
    if span == Some(["100", "250"]) {
        audio::assert_half_source_estimate(h, s.preview.bytes);
    }
    SendMessageW(
        h,
        WM_COMMAND,
        Some(WPARAM(id.into())),
        Some(LPARAM(child.0 as isize)),
    );
    assert!(s.choice.get().is_none(), "format click is not confirmation");
    if FORMATS
        .iter()
        .any(|&(button, format)| button == id && (!sound || format == Format::Mp4))
    {
        confirm_button(h);
    }
    let choice = s.choice.get();
    drop(_win);
    assert!(
        !IsWindow(Some(h)).as_bool(),
        "owned export dialog must be destroyed"
    );
    choice
}
unsafe fn confirm_button(h: HWND) {
    let button = GetDlgItem(Some(h), 1).unwrap();
    SendMessageW(
        h,
        WM_COMMAND,
        Some(WPARAM(1)),
        Some(LPARAM(button.0 as isize)),
    );
}
unsafe fn inspect_gif(path: &Path, delays: [u8; 2]) {
    let mut b = fs::read(path).unwrap();
    assert_eq!(&b[..6], b"GIF89a");
    for delay in delays {
        assert!(b
            .windows(8)
            .any(|v| v == [0x21, 0xf9, 4, 5, delay, 0, 0, 0]));
    }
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
unsafe fn inspect_mp4(path: &Path, end_hns: i64) {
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
    let mut ends = Vec::new();
    for _ in 0..16 {
        let mut flags = 0;
        let mut s = None;
        reader
            .ReadSample(v, 0, None, Some(&mut flags), None, Some(&mut s))
            .unwrap();
        if let Some(sample) = s {
            let pts = sample.GetSampleTime().unwrap();
            assert!((pts - ends.last().copied().unwrap_or(0_i64)).abs() <= 10);
            ends.push(pts + sample.GetSampleDuration().unwrap());
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
    }
    assert_eq!(ends.len(), 2, "one sample per distinct held image");
    assert!((ends[1] - end_hns).abs() <= 10, "{ends:?}");
}
#[test]
fn protected_format_buttons_publish_matching_decodable_files_without_overwrite() {
    private_export_process::run(check_format_buttons);
}
fn check_format_buttons() {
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
        assert!(click(2, &d, None).is_none());
        for (id, fmt) in FORMATS {
            for span in [None, Some(["50", "200"])] {
                let c = click(id, &d, span).unwrap();
                assert_eq!(c.format, fmt);
                assert_eq!(c.range, span.map(|_| [50, 200]));
                let movie = movie(&d, &stop);
                let leases = crate::install_file_leases::directories(&d.0, |_, _| Ok(())).unwrap();
                let old = d.0.join(format!("Recording.{}", fmt.extension()));
                fs::write(&old, b"previous").unwrap();
                Staged::prepare_recording(leases.last().unwrap(), movie, c, &stop)
                    .unwrap()
                    .commit_recording()
                    .unwrap();
                assert_eq!(fs::read(&old).unwrap(), b"previous");
                let out = d.0.join(format!("Recording_2.{}", fmt.extension()));
                assert!(out.is_file(), "{out:?}");
                assert_eq!(fs::read_dir(&d.0).unwrap().count(), 2);
                match fmt {
                    Format::Webp => {
                        let mut dec =
                            image_webp::WebPDecoder::new(Cursor::new(fs::read(&out).unwrap()))
                                .unwrap();
                        let ms = if span.is_some() {
                            [50, 100]
                        } else {
                            [100, 200]
                        };
                        assert_eq!(
                            (dec.loop_duration(), dec.num_frames()),
                            (u64::from(ms[0] + ms[1]), 2)
                        );
                        let mut px = vec![0; dec.output_buffer_size().unwrap()];
                        for (delay, color) in ms.into_iter().zip([[33, 12, 1], [88, 77, 22]]) {
                            assert_eq!(dec.read_frame(&mut px).unwrap(), delay);
                            assert_eq!(&px[..3], &color);
                        }
                    }
                    Format::Gif => {
                        inspect_gif(&out, if span.is_some() { [5, 10] } else { [10, 20] })
                    }
                    Format::Mp4 => {
                        inspect_mp4(&out, if span.is_some() { 1_500_000 } else { 3_000_000 })
                    }
                }
                fs::remove_file(out).unwrap();
                fs::remove_file(old).unwrap();
            }
        }
    }
}
#[test]
fn invalid_trim_and_cancel_leave_no_publishable_choice_or_files() {
    let d = Dir::new();
    unsafe {
        for bad in [
            ["", "300"],
            ["x", "300"],
            ["100", "100"],
            ["200", "50"],
            ["0", "301"],
            ["123456", "300"],
        ] {
            assert!(click(20, &d, Some(bad)).is_none(), "{bad:?}");
        }
        assert!(click(2, &d, Some(["100", "300"])).is_none());
        let p = preview::prepare(movie(&d, &AtomicBool::new(false)), &AtomicBool::new(false))
            .unwrap()
            .1;
        let s = State::new(p);
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&s as *const _ as isize),
        )
        .unwrap();
        let _win = crate::desktop::Window(h);
        let own = GetDlgItem(Some(h), 20).unwrap();
        crate::desktop::modal_bitmap_fixture::print(h, "record-trim");
        SendMessageW(h, WM_COMMAND, Some(WPARAM(20)), Some(LPARAM(0)));
        SendMessageW(
            h,
            WM_COMMAND,
            Some(WPARAM((1 << 16) | 20)),
            Some(LPARAM(own.0 as isize)),
        );
        assert!(s.choice.get().is_none());
        assert_eq!(
            click(20, &d, Some(["100", "300"])).unwrap().range,
            Some([100, 300])
        );
    }
    let m = movie(&d, &AtomicBool::new(false));
    assert!(preview::prepare(m, &AtomicBool::new(true)).is_err());
    assert_eq!(fs::read_dir(&d.0).unwrap().count(), 0);
}
#[test]
fn cancelled_format_export_never_returns_publishable_stage() {
    let d = Dir::new();
    for (_, fmt) in FORMATS {
        let m = movie(&d, &AtomicBool::new(false));
        let dirs = crate::install_file_leases::directories(&d.0, |_, _| Ok(())).unwrap();
        let error = Staged::prepare_recording(
            dirs.last().unwrap(),
            m,
            Choice::full(fmt),
            &AtomicBool::new(true),
        )
        .err()
        .expect("pre-cancelled recording must not return a stage");
        assert_eq!(error.kind(), std::io::ErrorKind::Interrupted, "{fmt:?}");
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 0);
    }
}

#[test]
fn long_six_digit_duration_dialog_accepts_full_and_trimmed_spans_and_rejects_seven_digits() {
    private_export_process::run(check_long_duration);
}
fn check_long_duration() {
    let d = Dir::new();
    let stop = AtomicBool::new(false);
    let long_movie = || {
        Session::start(&d.0, [2, 2], 30, 125_000, 65536, 0, &stop)
            .unwrap()
            .tick(0, || Ok([1, 12, 33, 255].repeat(4).into()))
            .unwrap()
            .finish(125_000)
            .unwrap()
    };
    let drive = |id: u16, span: Option<[&str; 2]>| unsafe {
        let (_, p) = preview::prepare(long_movie(), &stop).unwrap();
        assert_eq!(p.duration, 125_000);
        let s = State::new(p);
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&s as *const _ as isize),
        )
        .unwrap();
        let _win = crate::desktop::Window(h);
        if let Some([a, b]) = span {
            SetDlgItemTextW(h, 32, &HSTRING::from(a)).unwrap();
            SetDlgItemTextW(h, 34, &HSTRING::from(b)).unwrap();
        }
        let child = GetDlgItem(Some(h), i32::from(id)).unwrap();
        SendMessageW(
            h,
            WM_COMMAND,
            Some(WPARAM(id.into())),
            Some(LPARAM(child.0 as isize)),
        );
        assert!(s.choice.get().is_none());
        confirm_button(h);
        s.choice.get()
    };
    let full = drive(20, None).unwrap();
    assert_eq!((full.format, full.range), (Format::Webp, None));
    let trimmed = drive(22, Some(["100000", "125000"])).unwrap();
    assert_eq!(
        (trimmed.format, trimmed.range),
        (Format::Mp4, Some([100_000, 125_000]))
    );
    assert!(drive(20, Some(["0", "1000000"])).is_none());
    assert!(drive(20, Some(["125001", "125000"])).is_none());
}

#[test]
fn timeline_cancel_retires_only_its_own_drag() {
    private_export_process::run(|| unsafe {
        let d = Dir::new();
        let stop = AtomicBool::new(false);
        let (_, p) = preview::prepare(movie(&d, &stop), &stop).unwrap();
        let s = State::new(p);
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&s as *const _ as isize),
        )
        .unwrap();
        let _win = crate::desktop::Window(h);
        let bar = GetDlgItem(Some(h), i32::from(TIMELINE_ID)).unwrap();
        let send = |msg| SendMessageW(bar, msg, Some(WPARAM(1)), Some(LPARAM(25)));
        SetCapture(h);
        assert_eq!(GetCapture(), h);
        send(WM_LBUTTONDOWN);
        assert_eq!(GetCapture(), h);
        assert!(s.drag_end.get().is_none());
        ReleaseCapture().unwrap();

        send(WM_LBUTTONDOWN);
        assert_eq!(GetCapture(), bar);
        assert!(s.drag_end.get().is_some());
        send(WM_CANCELMODE);
        assert!(s.drag_end.get().is_none());
        assert!(GetCapture().is_invalid());
        let before = range(h, &s);
        SetCapture(bar); // A later owner can reuse the same HWND.
        send(WM_LBUTTONUP);
        assert_eq!(GetCapture(), bar);
        assert_eq!(range(h, &s), before);
        ReleaseCapture().unwrap();
    });
}

#[test]
fn export_dialog_places_near_recorded_region_instead_of_top_left_origin() {
    let work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    let region = RECT {
        left: 1100,
        top: 520,
        right: 1500,
        bottom: 820,
    };
    let (x, y) = layout::placement_near_region(360, 320, region, work, 10);
    assert_eq!(x, 1510, "fits right of recorded region");
    assert!((500..=620).contains(&y));
    assert_ne!((x, y), (0, 0));

    let fullscreen = work;
    let (fx, fy) = layout::placement_near_region(360, 320, fullscreen, work, 10);
    assert_eq!((fx, fy), ((1920 - 360) / 2, (1040 - 320) / 2));
}
