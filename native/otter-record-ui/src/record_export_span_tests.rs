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
        let _win = crate::Window(h);
        let own = GetDlgItem(Some(h), 20).unwrap();
        crate::modal_bitmap_fixture::print(h, "record-trim");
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
        let error = crate::export_image_autosave::archive_file::prepare_recording(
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
        let _win = crate::Window(h);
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

unsafe fn with_timeline(duration: u32, body: impl FnOnce(HWND, &State)) {
    let d = Dir::new();
    let movie = apng_speed::solid_movie(&d.0, [16, 16], 30, &[(0, [1, 12, 33, 255])], duration);
    let (_, p) = preview::prepare(movie, &AtomicBool::new(false)).unwrap();
    let s = State::new(p);
    let h = CreateDialogIndirectParamW(
        None,
        template().as_ptr().cast(),
        None,
        Some(proc),
        LPARAM(&s as *const _ as isize),
    )
    .unwrap();
    let _win = crate::Window(h);
    body(h, &s);
}

#[test]
fn studio_displays_tenths_but_exports_exact_source_and_edited_milliseconds() {
    private_export_process::run(|| unsafe {
        with_timeline(142_350, |h, s| {
            assert_eq!(read_item_string(h, 32), "00:00.0");
            assert_eq!(read_item_string(h, 34), "02:22.3");
            assert_eq!(range(h, s), Some([0, 142_350]));
            let summary = read_item_string(h, 35);
            assert!(
                summary.contains("02:22.3") && summary.contains("KB"),
                "{summary}"
            );
            assert!(!summary.contains("142350") && !summary.contains(" ms"));
            confirm_button(h);
            assert_eq!(s.choice.get().unwrap().range, None);
        });
        with_timeline(142_350, |h, s| {
            let blur = |id: u16| {
                let field = GetDlgItem(Some(h), i32::from(id)).unwrap();
                SendMessageW(
                    h,
                    WM_COMMAND,
                    Some(WPARAM(((EN_KILLFOCUS as usize) << 16) | usize::from(id))),
                    Some(LPARAM(field.0 as isize)),
                );
            };
            SetDlgItemTextW(h, 32, w!("1234")).unwrap();
            blur(32);
            assert_eq!(read_item_string(h, 32), "00:01.2");
            assert_eq!(range(h, s), Some([1234, 142_350]));
            SetDlgItemTextW(h, 34, w!("02:22.3")).unwrap();
            blur(34);
            assert_eq!(range(h, s), Some([1234, 142_300]));
            player::set_scrub_ms(h, s, 142_321, true);
            assert_eq!(read_item_string(h, 34), "02:22.3");
            assert_eq!(s.plan.borrow().trim, [1234, 142_321]);
            confirm_button(h);
            assert_eq!(s.choice.get().unwrap().range, Some([1234, 142_321]));
        });
    });
}

#[test]
fn studio_segment_clicks_seek_without_cycling_and_trash_removes_only_selection() {
    private_export_process::run(|| unsafe {
        use otter_core::record_timeline_edits::SegmentOp::*;
        use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
        with_timeline(4000, |h, s| {
            let bar = GetDlgItem(Some(h), i32::from(TIMELINE_ID)).unwrap();
            let mut rc = RECT::default();
            GetClientRect(bar, &mut rc).unwrap();
            let send = |msg, pct| {
                let x: i32 = rc.right * pct / 100;
                let p = LPARAM((((rc.bottom / 2) << 16) | x) as isize);
                SendMessageW(bar, msg, None, Some(p));
            };
            let click = |id: u16| {
                let button = GetDlgItem(Some(h), i32::from(id)).unwrap();
                assert!(IsWindowEnabled(button).as_bool(), "button {id}");
                SendMessageW(
                    h,
                    WM_COMMAND,
                    Some(WPARAM(usize::from(id))),
                    Some(LPARAM(button.0 as isize)),
                );
            };
            s.plan.borrow_mut().upsert_segment(200, 650, Cut).unwrap();
            s.plan
                .borrow_mut()
                .upsert_segment(1200, 2600, Speed2x)
                .unwrap();
            for (id, expected) in [
                (layout::ID_SEG_2X, Speed2x),
                (layout::ID_SEG_4X, Speed4x),
                (layout::ID_SEG_8X, Speed8x),
                (layout::ID_SEG_CUT, Cut),
            ] {
                send(WM_LBUTTONDOWN, 40);
                send(WM_LBUTTONUP, 40);
                assert_eq!(s.selected_seg.get(), Some(1));
                click(id);
                assert_eq!(s.plan.borrow().segments()[1].op, expected);
                let plan = *s.plan.borrow();
                for _ in 0..2 {
                    s.focus.set(ScrubFocus::Start);
                    send(WM_LBUTTONDOWN, 40);
                    send(WM_LBUTTONUP, 40);
                    assert_eq!(s.selected_seg.get(), Some(1));
                    assert_eq!(s.focus.get(), ScrubFocus::Playhead(1900));
                    assert_eq!(*s.plan.borrow(), plan, "clicked {expected:?}");
                }
                let summary = read_item_string(h, 35);
                assert!(
                    summary.contains("00:04.0") && summary.contains("→") && summary.contains("KB"),
                    "{summary}"
                );
            }
            let before = *s.plan.borrow();
            send(WM_LBUTTONDOWN, 40);
            send(WM_MOUSEMOVE, 80);
            assert!(matches!(s.focus.get(), ScrubFocus::Playhead(3100..=3300)));
            send(WM_LBUTTONUP, 80);
            assert_eq!(*s.plan.borrow(), before);
            click(layout::ID_SEG_DELETE_SPEED);
            assert_eq!(s.plan.borrow().segments(), &before.segments()[..1]);
            assert_eq!(s.selected_seg.get(), Some(0));
            click(layout::ID_SEG_4X);
            click(layout::ID_SEG_DELETE_SPEED);
            assert!(s.plan.borrow().is_empty());
            assert_eq!(s.selected_seg.get(), None);
        });
    });
}

#[test]
fn studio_gap_and_edge_drags_keep_exact_edits_and_selection_across_trim() {
    private_export_process::run(|| unsafe {
        use otter_core::record_timeline_edits::SegmentOp;
        with_timeline(10000, |h, s| {
            let bar = GetDlgItem(Some(h), i32::from(TIMELINE_ID)).unwrap();
            let axis = seek::Axis::new(bar, s.preview.duration);
            let send = |msg, ms| {
                let p = LPARAM((((axis.bounds.bottom / 2) << 16) | axis.px(ms)) as isize);
                SendMessageW(bar, msg, None, Some(p));
            };
            send(WM_LBUTTONDOWN, 2000);
            send(WM_MOUSEMOVE, 5500);
            assert!(s.plan.borrow().is_empty());
            send(WM_LBUTTONUP, 5500);
            let original = *s.plan.borrow();
            assert_eq!(original.len(), 1);
            let seg = original.segments()[0];
            assert_eq!(seg.op, SegmentOp::Speed4x);
            assert_eq!(seg.start_ms, axis.ms(axis.px(2000)));
            assert_eq!(seg.end_ms, axis.ms(axis.px(5500)));
            send(WM_LBUTTONDOWN, seg.end_ms);
            send(WM_MOUSEMOVE, 7000);
            send(WM_CANCELMODE, 7000);
            assert_eq!(*s.plan.borrow(), original);
            send(WM_LBUTTONDOWN, seg.end_ms);
            send(WM_LBUTTONUP, 7000);
            assert!(s.plan.borrow().segments()[0].end_ms.abs_diff(7000) < 50);
            s.plan
                .borrow_mut()
                .upsert_segment(7700, 9200, SegmentOp::Cut)
                .unwrap();
            s.selected_seg.set(Some(1));
            player::set_scrub_ms(h, s, 7357, false);
            assert_eq!(read_item_string(h, 32), "00:07.3");
            assert_eq!(s.selected_seg.get(), Some(0));
            assert_eq!(s.plan.borrow().segments()[0].op, SegmentOp::Cut);
            send(WM_LBUTTONDOWN, 7357);
            send(WM_LBUTTONUP, 7357);
            assert_eq!(range(h, s), Some([7357, 10000]));
            player::set_scrub_ms(h, s, 9257, false);
            assert!(s.plan.borrow().is_empty());
            assert_eq!(s.selected_seg.get(), None);
        });
    });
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
        let _win = crate::Window(h);
        let bar = GetDlgItem(Some(h), i32::from(TIMELINE_ID)).unwrap();
        let mut bounds = RECT::default();
        GetClientRect(bar, &mut bounds).unwrap();
        let p = LPARAM(((bounds.bottom / 2 << 16) | (bounds.right / 2)) as isize);
        let send = |msg| SendMessageW(bar, msg, Some(WPARAM(1)), Some(p));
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
                crate::export_image_autosave::archive_file::prepare_recording(
                    dirs.last().unwrap(),
                    m,
                    choice,
                    &stop,
                )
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
