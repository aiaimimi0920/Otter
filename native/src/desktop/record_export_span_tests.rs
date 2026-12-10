use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};

pub(super) unsafe fn inspect_gif(path: &Path, delays: [u8; 2]) {
    let b = fs::read(path).unwrap();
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
        SetCapture(bar);
        send(WM_LBUTTONUP);
        assert_eq!(GetCapture(), bar);
        assert_eq!(range(h, &s), before);
        ReleaseCapture().unwrap();
    });
}

#[test]
fn mixed_edit_mp4_submits_full_pcm_at_15_30_and_60_fps() {
    private_export_process::run(|| {
        let d = Dir::new();
        let stop = AtomicBool::new(false);
        let dirs = crate::install_file_leases::directories(&d.0, |_, _| Ok(())).unwrap();
        use otter_core::record_timeline_edits::SegmentOp::*;
        let mut plan = TimelinePlan::full(1201);
        for (start, end, op) in [
            (0, 201, Speed2x),
            (201, 404, Cut),
            (404, 609, Speed4x),
            (609, 810, Speed8x),
        ] {
            plan.upsert_segment(start, end, op).unwrap();
        }
        for fps in [15, 30, 60] {
            let m = Session::start(&d.0, [64, 64], fps, 1500, 256 << 10, 0, &stop)
                .unwrap()
                .tick(0, || Ok([20, 40, 60, 255].repeat(64 * 64).into()))
                .unwrap()
                .tick(602, || Ok([40, 60, 80, 255].repeat(64 * 64).into()))
                .unwrap()
                .finish(1201)
                .unwrap()
                .with_audio(Some(
                    otter_runtime::record_session::audio::fixture::sine_track(&[(1201, 800.0)]),
                ));
            let mut choice = Choice::full(Format::Mp4);
            choice.plan = Some(plan);
            // Staging must call Mp4::finish, which rejects any PCM count mismatch.
            drop(
                Staged::prepare_recording(dirs.last().unwrap(), m, choice, &stop)
                    .unwrap_or_else(|e| panic!("{fps} fps mixed edit: {e}")),
            );
        }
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
