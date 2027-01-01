use super::*;
use otter_core::record_timeline_edits::{SegmentOp, TimelinePlan};
use otter_runtime::record_session::audio::fixture::sine_track;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

pub(super) fn solid_movie(
    dir: &Path,
    size: [u16; 2],
    fps: u32,
    spans: &[(u32, [u8; 4])],
    total_ms: u32,
) -> Recording {
    let stop = AtomicBool::new(false);
    let mut s = Session::start(
        dir,
        size,
        fps,
        u64::from(total_ms) + 1000,
        8 << 20,
        0,
        &stop,
    )
    .unwrap();
    let n = usize::from(size[0]) * usize::from(size[1]);
    for &(t, px) in spans {
        s = s.tick(u64::from(t), || Ok(px.repeat(n).into())).unwrap();
    }
    s.finish(u64::from(total_ms)).unwrap()
}

#[test]
fn export_apng_and_multisegment_mp4_gif_end_to_end() {
    private_export_process::run(|| unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        struct Rt;
        impl Drop for Rt {
            fn drop(&mut self) {
                unsafe {
                    MFShutdown().unwrap();
                    CoUninitialize();
                }
            }
        }
        let _rt = Rt;
        let d = Dir::new();
        let stop = AtomicBool::new(false);
        let leases = crate::install_file_leases::directories(&d.0, |_, _| Ok(())).unwrap();
        let dir_file = leases.last().unwrap();

        // 1. Dialog APNG button (ID=23) publishes .png with valid acTL + decodable frames.
        let apng_choice = click(layout::ID_FORMAT_APNG, &d, None).unwrap();
        assert_eq!(apng_choice.format, Format::Apng);
        assert_eq!(apng_choice.format.extension(), "png");
        crate::export_image_autosave::archive_file::prepare_recording(
            dir_file,
            movie(&d, &stop),
            apng_choice,
            &stop,
        )
        .unwrap()
        .commit_recording()
        .unwrap();
        let apng_path = d.0.join("Recording.png");
        let apng_bytes = fs::read(&apng_path).unwrap();
        assert!(apng_bytes.windows(4).any(|w| w == b"acTL"));
        let mut dec = png::Decoder::new(Cursor::new(&apng_bytes))
            .read_info()
            .unwrap();
        let mut buf = vec![0; dec.output_buffer_size().unwrap()];
        let f0 = dec.next_frame(&mut buf).unwrap();
        assert_eq!((f0.width, f0.height, &buf[..3]), (63, 61, &[33, 12, 1][..]));
        let f1 = dec.next_frame(&mut buf).unwrap();
        assert_eq!(
            (f1.width, f1.height, &buf[..3]),
            (63, 61, &[88, 77, 22][..])
        );
        fs::remove_file(&apng_path).unwrap();

        // Exact 2x2 downsampling from the decoder must preserve channel order and time.
        let mut half = Choice::full(Format::Apng);
        half.scale = otter_core::record_timecode::ScalePreset::Scale50;
        let frames = solid_movie(
            &d.0,
            [64, 48],
            30,
            &[(0, [9, 20, 71, 255]), (100, [99, 10, 41, 255])],
            300,
        );
        crate::export_image_autosave::archive_file::prepare_recording(
            dir_file, frames, half, &stop,
        )
        .unwrap()
        .commit_recording()
        .unwrap();
        let mut scaled = png::Decoder::new(Cursor::new(fs::read(&apng_path).unwrap()))
            .read_info()
            .unwrap();
        assert_eq!(scaled.info().animation_control.unwrap().num_frames, 2);
        for (ms, rgb) in [(100, [71, 20, 9]), (200, [41, 10, 99])] {
            let frame = scaled.next_frame(&mut buf).unwrap();
            assert_eq!((frame.width, frame.height), (32, 24));
            assert!(buf[..frame.buffer_size()].chunks_exact(3).all(|p| p == rgb));
            let control = scaled.info().frame_control.unwrap();
            assert_eq!((control.delay_num, control.delay_den), (ms, 1000));
        }
        fs::remove_file(&apng_path).unwrap();

        // 2. Cut + 4x speed MP4 with audio verified via MFCreateSourceReaderFromURL.
        let m4 = solid_movie(
            &d.0,
            [64, 64],
            30,
            &[
                (0, [10, 20, 30, 255]),
                (1000, [40, 50, 60, 255]),
                (2000, [70, 80, 90, 255]),
                (3000, [100, 110, 120, 255]),
            ],
            4_000,
        )
        .with_audio(Some(sine_track(&[
            (1000, 400.0),
            (2000, 800.0),
            (1000, 1200.0),
        ])));
        let mut plan_mp4 = TimelinePlan::full(4_000);
        plan_mp4
            .upsert_segment(1_000, 2_000, SegmentOp::Cut)
            .unwrap();
        plan_mp4
            .upsert_segment(2_000, 3_000, SegmentOp::Speed4x)
            .unwrap();
        let mut mp4_choice = Choice::full(Format::Mp4);
        mp4_choice.plan = Some(plan_mp4);
        crate::export_image_autosave::archive_file::prepare_recording(
            dir_file, m4, mp4_choice, &stop,
        )
        .unwrap()
        .commit_recording()
        .unwrap();
        let mp4_path = d.0.join("Recording.mp4");
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(mp4_path.as_os_str()), None).unwrap();
        let a = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let mut ends = [0i64; 2];
        for (idx, stream) in [a, v].into_iter().enumerate() {
            for _ in 0..512 {
                let (mut flags, mut t, mut sample) = (0, 0, None);
                r.ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut t),
                    Some(&mut sample),
                )
                .unwrap();
                if let Some(s) = sample {
                    ends[idx] = t + s.GetSampleDuration().unwrap();
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    break;
                }
            }
        }
        assert!(
            (ends[1] - 22_500_000).abs() <= 20_000,
            "video end {:?}",
            ends[1]
        );
        assert!(
            (ends[0] - 22_500_000).abs() <= 450_000,
            "audio end {:?}",
            ends[0]
        );
        drop(r);
        fs::remove_file(&mp4_path).unwrap();

        // 3. 8x speed 60fps GIF never emits < 2cs frames and equals 50cs total.
        let mut s60 = Session::start(&d.0, [16, 16], 60, 5_000, 8 << 20, 0, &stop).unwrap();
        for i in 0..240u32 {
            let t = (i * 1000).div_ceil(60);
            let px = [(i & 255) as u8, 120, 200, 255].repeat(256);
            s60 = s60.tick(u64::from(t), || Ok(px.into())).unwrap();
        }
        let m60 = s60.finish(4_000).unwrap();
        let mut plan_gif = TimelinePlan::full(4_000);
        plan_gif
            .upsert_segment(0, 4_000, SegmentOp::Speed8x)
            .unwrap();
        let mut gif_choice = Choice::full(Format::Gif);
        gif_choice.plan = Some(plan_gif);
        crate::export_image_autosave::archive_file::prepare_recording(
            dir_file, m60, gif_choice, &stop,
        )
        .unwrap()
        .commit_recording()
        .unwrap();
        let gif_bytes = fs::read(d.0.join("Recording.gif")).unwrap();
        let delays: Vec<u16> = gif_bytes
            .windows(8)
            .filter(|w| w[0..4] == [0x21, 0xf9, 4, 5])
            .map(|w| u16::from_le_bytes([w[4], w[5]]))
            .collect();
        assert!(!delays.is_empty());
        assert!(delays.iter().all(|&cs| cs >= 2), "{delays:?}");
        assert_eq!(delays.iter().sum::<u16>(), 50);
        fs::remove_file(d.0.join("Recording.gif")).unwrap();
    });
}

#[test]
fn dialog_auto_idle_and_all_cut_validation_enforce_ui_contract() {
    private_export_process::run(|| unsafe {
        // Check a scaled secondary work area and the Chinese studio in a private child.
        ui_text::set_language(ui_text::DisplayLanguage::SimplifiedChinese);
        let work = RECT {
            left: -1366,
            top: 0,
            right: 0,
            bottom: 728,
        };
        assert_eq!(layout::font_points(work, 96), 9);
        assert_eq!(layout::font_points(work, 120), 7);
        assert_eq!(
            layout::font_points(
                RECT {
                    bottom: 768,
                    ..work
                },
                120
            ),
            8
        );
        let d = Dir::new();
        let stop = AtomicBool::new(false);
        let mut pointer = otter_core::record_pointer_log::PointerLog::new([640, 360]);
        pointer.push_sample(0, 285., 215.);
        pointer.push_sample(500, 325., 178.);
        pointer.push_click(
            500,
            325.,
            178.,
            otter_core::record_burnin_model::RippleButton::Right,
            true,
        );
        let idle_mov = solid_movie(
            &d.0,
            [640, 360],
            30,
            &[
                (0, [31, 23, 15, 255]),
                (500, [80, 90, 100, 255]),
                (2_900, [200, 10, 20, 255]),
            ],
            3_200,
        )
        .with_auto_zoom_meta(true, true, Some(pointer), None)
        .with_audio(Some(sine_track(&[
            (320, 420.),
            (180, 0.),
            (2400, 880.),
            (300, 660.),
        ])));
        let (_, p) = preview::prepare(idle_mov, &stop).unwrap();
        assert!(p.waveform.is_some());
        assert_eq!(p.idle_spans, vec![[500, 2_900]]);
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
        let rect = |id: u16| {
            let mut rc = RECT::default();
            GetWindowRect(GetDlgItem(Some(h), i32::from(id)).unwrap(), &mut rc).unwrap();
            rc
        };
        let (timeline, zoom_bar) = (rect(TIMELINE_ID), rect(zoom_ui::ID_ZOOM_TRACK));
        assert_eq!(
            (timeline.left, timeline.right),
            (zoom_bar.left, zoom_bar.right)
        );
        assert_eq!(timeline.bottom, zoom_bar.top);
        assert!(rect(30).bottom < timeline.top);
        assert!(rect(30).right < rect(beautify_ui::ID_B_ENABLE).left);
        let camera = [
            beautify_ui::PIP_LABEL,
            beautify_ui::ID_PIP_SIZE,
            beautify_ui::PIP_VALUE,
            beautify_ui::ID_PIP_RESET,
        ]
        .map(rect);
        let center = i32::midpoint(camera[1].top, camera[1].bottom);
        assert!(camera.iter().all(|r| r.top < center && center < r.bottom));
        assert!(camera.windows(2).all(|pair| pair[0].right <= pair[1].left));
        assert!(camera[3].right <= rect(beautify_ui::ID_B_ENABLE).right);
        assert!(rect(layout::ID_SEG_AUTO_IDLE).right < rect(layout::ID_SEG_CLEAR_SPEED).left);
        assert!(rect(layout::ID_SEG_CLEAR_SPEED).bottom < timeline.top);
        let row = rect(ID_PLAY);
        let mut previous = row.right;
        for id in [
            layout::ID_REWIND,
            layout::ID_SEG_CUT,
            layout::ID_SEG_AUTO_IDLE,
            layout::ID_SEG_2X,
            layout::ID_SEG_4X,
            layout::ID_SEG_8X,
            layout::ID_SEG_DELETE_SPEED,
            layout::ID_SEG_CLEAR_SPEED,
            zoom_ui::ID_ZOOM_AUTO,
            zoom_ui::ID_ZOOM_RIGHT,
            zoom_ui::ID_ZOOM_S15,
            zoom_ui::ID_ZOOM_S18,
            zoom_ui::ID_ZOOM_S22,
            zoom_ui::ID_ZOOM_S25,
            zoom_ui::ID_ZOOM_DELETE,
            zoom_ui::ID_ZOOM_CLEAR,
        ] {
            let button = rect(id);
            assert!(
                button.left >= previous && button.right <= rect(30).right,
                "button {id}"
            );
            assert!(
                button.top < row.bottom && button.bottom > row.top,
                "button {id}"
            );
            previous = button.right;
        }
        let metadata = read_item_string(h, i32::from(layout::ID_METADATA));
        assert!(
            metadata.contains("30 fps") && metadata.contains("00:03.2"),
            "{metadata}"
        );
        let auto_btn = GetDlgItem(Some(h), i32::from(layout::ID_SEG_AUTO_IDLE)).unwrap();
        let clear = GetDlgItem(Some(h), i32::from(layout::ID_SEG_CLEAR_SPEED)).unwrap();
        assert_eq!(
            read_item_string(h, i32::from(layout::ID_SEG_AUTO_IDLE)),
            "智能生成加速"
        );
        assert_eq!(
            read_item_string(h, i32::from(layout::ID_SEG_CLEAR_SPEED)),
            "清空加速"
        );
        assert!(IsWindowEnabled(auto_btn).as_bool());
        assert!(!IsWindowEnabled(clear).as_bool());
        SendMessageW(
            h,
            WM_COMMAND,
            Some(WPARAM(usize::from(layout::ID_SEG_AUTO_IDLE))),
            Some(LPARAM(auto_btn.0 as isize)),
        );
        assert_eq!(s.plan.borrow().len(), 1);
        assert_eq!(
            (
                s.plan.borrow().segments()[0].start_ms,
                s.plan.borrow().segments()[0].end_ms
            ),
            (650, 2_750)
        );
        let ok_btn = GetDlgItem(Some(h), 1).unwrap();
        assert!(IsWindowEnabled(ok_btn).as_bool());

        let click = |id: u16| {
            let btn = GetDlgItem(Some(h), i32::from(id)).unwrap();
            SendMessageW(
                h,
                WM_COMMAND,
                Some(WPARAM(usize::from(id))),
                Some(LPARAM(btn.0 as isize)),
            );
        };
        assert!(IsWindowEnabled(clear).as_bool());
        assert!(!IsWindowEnabled(auto_btn).as_bool());
        click(layout::ID_SEG_DELETE_SPEED);
        assert!(s.plan.borrow().is_empty());
        click(layout::ID_SEG_AUTO_IDLE);
        assert_eq!(s.plan.borrow().len(), 1);
        for (id, title) in [
            (layout::ID_SEG_DELETE_SPEED, "删除选中片段"),
            (zoom_ui::ID_ZOOM_AUTO, "智能生成缩放"),
            (zoom_ui::ID_ZOOM_RIGHT, "智能生成右键点击缩放"),
            (zoom_ui::ID_ZOOM_DELETE, "删除缩放"),
            (zoom_ui::ID_ZOOM_CLEAR, "清空缩放"),
            (beautify_ui::ID_PIP_RESET, "重置"),
        ] {
            assert_eq!(read_item_string(h, i32::from(id)), title);
        }
        for gone in [94, 95, 97] {
            assert!(GetDlgItem(Some(h), gone).is_err());
        }
        let bar = GetDlgItem(Some(h), i32::from(zoom_ui::ID_ZOOM_TRACK)).unwrap();
        let send = |msg, pct| {
            let x: i32 = (zoom_bar.right - zoom_bar.left) * pct / 100;
            let y = (zoom_bar.bottom - zoom_bar.top) / 2;
            SendMessageW(bar, msg, None, Some(LPARAM(((y << 16) | x) as isize)));
        };
        send(WM_LBUTTONDOWN, 55);
        send(WM_MOUSEMOVE, 10);
        assert!(s.zoom.borrow().is_empty());
        send(WM_CANCELMODE, 10);
        assert!(s.zoom.borrow().is_empty());
        send(WM_LBUTTONDOWN, 55);
        send(WM_MOUSEMOVE, 10);
        send(WM_LBUTTONUP, 10);
        let zoom = *s.zoom.borrow();
        assert_eq!(zoom.len(), 1);
        assert_eq!(s.selected_zoom.get(), Some(0));
        let seg = zoom.segments()[0];
        assert!(seg.start_ms < 400 && seg.end_ms > 1600);
        send(WM_LBUTTONDOWN, 90);
        send(WM_LBUTTONUP, 20);
        assert_eq!(s.zoom.borrow().len(), 2);
        assert_eq!(s.zoom.borrow().segments()[0], seg);
        assert_eq!(s.zoom.borrow().segments()[1].start_ms, seg.end_ms);
        click(zoom_ui::ID_ZOOM_DELETE);
        assert_eq!(s.selected_zoom.get(), Some(0));
        send(WM_LBUTTONDOWN, 30);
        send(WM_LBUTTONUP, 30);
        assert_eq!(*s.zoom.borrow(), zoom);
        click(79);
        click(76);
        assert_eq!(s.beautify.get().preset, 4);
        s.focus.set(ScrubFocus::Playhead(450));
        let segments = s.plan.borrow().segments().to_vec();
        crate::modal_bitmap_fixture::recording_pair(h, "recording-studio-zh", false);
        assert_eq!(s.focus.get(), ScrubFocus::Playhead(450));
        assert_eq!(s.plan.borrow().segments(), segments.as_slice());
        assert_eq!(*s.zoom.borrow(), zoom);
        assert_eq!(s.beautify.get().preset, 4);
        let audio_note = || read_item_string(h, i32::from(ID_AUDIO_NOTE));
        click(layout::ID_FORMAT_APNG);
        assert!(audio_note().contains("APNG"));
        click(22); // MP4 keeps the audio track.
        assert!(audio_note().is_empty());
        s.selected_seg.set(None);
        click(layout::ID_SEG_CLEAR_SPEED);
        assert!(s.plan.borrow().is_empty());
        assert_eq!(*s.zoom.borrow(), zoom);
        assert!(!IsWindowEnabled(clear).as_bool());
        {
            let mut plan = s.plan.borrow_mut();
            plan.upsert_segment(1200, 1500, SegmentOp::Cut).unwrap();
            plan.upsert_segment(1700, 2100, SegmentOp::Speed8x).unwrap();
        }
        click(layout::ID_SEG_AUTO_IDLE);
        assert_eq!(s.plan.borrow().len(), 5);
        assert_eq!(s.plan.borrow().segments()[3].op, SegmentOp::Speed8x);
        s.selected_seg.set(Some(1));
        click(layout::ID_SEG_CLEAR_SPEED);
        assert_eq!(s.selected_seg.get(), Some(0));
        assert_eq!(s.plan.borrow().len(), 1);
        assert_eq!(s.plan.borrow().segments()[0].op, SegmentOp::Cut);
        assert_eq!(s.plan.borrow().trim, [0, 3200]);
        assert_eq!(*s.zoom.borrow(), zoom);
        assert!(!IsWindowEnabled(clear).as_bool());
        assert!(IsWindowEnabled(auto_btn).as_bool());

        click(zoom_ui::ID_ZOOM_DELETE);
        assert!(s.zoom.borrow().is_empty());
        let delete = GetDlgItem(Some(h), i32::from(layout::ID_SEG_DELETE_SPEED)).unwrap();
        assert!(IsWindowEnabled(delete).as_bool());
        click(layout::ID_SEG_DELETE_SPEED);
        assert!(s.plan.borrow().is_empty());
        assert_eq!(s.selected_seg.get(), None);
        assert!(!IsWindowEnabled(delete).as_bool());
        s.focus.set(ScrubFocus::Playhead(2100));
        click(layout::ID_REWIND);
        assert_eq!(s.focus.get(), ScrubFocus::Start);

        // Cut entire trim span -> confirm button disabled and ID=35 shows all-cut warning.
        {
            let mut plan = s.plan.borrow_mut();
            plan.upsert_segment(0, 3_200, SegmentOp::Cut).unwrap();
        }
        export_panel::update(h, &s);
        assert!(!IsWindowEnabled(ok_btn).as_bool());
        let save_as = GetDlgItem(Some(h), i32::from(ID_SAVE_AS)).unwrap();
        assert!(!IsWindowEnabled(save_as).as_bool());
        let mut buf = [0u16; 256];
        let n = GetDlgItemTextW(h, 35, &mut buf) as usize;
        assert_eq!(
            String::from_utf16_lossy(&buf[..n]),
            ui_text::text("record-trim-all-cut-invalid")
        );
    });
}
