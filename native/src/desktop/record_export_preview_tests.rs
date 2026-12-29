//! Exercise native studio hit-testing and compare the actual output pixels to the preview.
use super::*;
use otter_core::record_auto_zoom::ZoomSegment;
use otter_runtime::record_session::webcam_track::WebcamOverlayWriter;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, IsWindowEnabled, ReleaseCapture};

fn coords(x: i32, y: i32) -> LPARAM {
    LPARAM((x as u16 as isize) | ((y as u16 as isize) << 16))
}

unsafe fn surface(pv: HWND) -> (crate::desktop::crop_input::Dib, DRAWITEMSTRUCT) {
    let mut dib = crate::desktop::crop_input::Dib::default();
    let mut item = DRAWITEMSTRUCT {
        CtlID: 30,
        hwndItem: pv,
        ..Default::default()
    };
    GetClientRect(pv, &mut item.rcItem).unwrap();
    item.hDC = dib
        .paint_custom(
            (item.rcItem.right as u32, item.rcItem.bottom as u32),
            64 << 20,
            |pixels, _| pixels.fill(0x44),
        )
        .unwrap();
    (dib, item)
}

unsafe fn repaint(h: HWND, pv: HWND, s: &State) -> preview_input::PreviewMap {
    let (_dib, item) = surface(pv);
    s.preview_map.set(None);
    SendMessageW(
        h,
        WM_DRAWITEM,
        Some(WPARAM(30)),
        Some(LPARAM(&item as *const _ as isize)),
    );
    s.preview_map.get().expect("studio preview render")
}

#[test]
fn playback_keeps_previous_frame_until_complete_commit_including_loop() {
    private_export_process::run(|| unsafe {
        let dir = Dir::new();
        let stop = AtomicBool::new(false);
        let (_, preview) = preview::prepare(movie(&dir, &stop), &stop).unwrap();
        let s = State::new(preview);
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&s as *const _ as isize),
        )
        .unwrap();
        let _win = crate::desktop::Window(h);
        let pv = GetDlgItem(Some(h), 30).unwrap();
        let (_dib, item) = surface(pv);
        let pixel = |dc| GetPixel(dc, item.rcItem.right / 2, item.rcItem.bottom / 2);
        let mut previous = COLORREF(0x444444);
        player::toggle_play(h, &s);
        for t in [0, 50, 100, 150, 200, 250, 0, 50, 100] {
            assert_eq!(s.focus.get(), ScrubFocus::Playhead(t));
            let expected = COLORREF(if t < 100 { 0x010c21 } else { 0x164d58 });
            assert_eq!(
                SendMessageW(pv, WM_ERASEBKGND, Some(WPARAM(item.hDC.0 as usize)), None).0,
                1
            );
            let (pending, map) = export_panel::compose_preview(h, &s, &item)
                .unwrap()
                .unwrap();
            assert!(map.is_some());
            assert_eq!(pixel(item.hDC), previous, "partial paint leaked at {t}");
            assert_eq!(pixel(pending.dc), expected, "staged frame at {t}");
            if t == 100 {
                drop(pending);
                assert_eq!(
                    pixel(item.hDC),
                    previous,
                    "discard erased the previous frame"
                );
                export_panel::paint_preview(h, &s, &item);
            } else {
                pending.commit().unwrap();
            }
            assert_eq!(pixel(item.hDC), expected, "presented frame at {t}");
            previous = expected;
            SendMessageW(h, WM_TIMER, Some(WPARAM(PLAY_TIMER_ID)), None);
        }
        SetDlgItemTextW(h, 34, w!("")).unwrap();
        export_panel::paint_preview(h, &s, &item);
        assert_eq!(
            pixel(item.hDC),
            previous,
            "incomplete trim must not flash black"
        );
    });
}

#[test]
fn record_dual_track_playhead_scrubs_only_playback_and_keeps_trim_and_both_edits() {
    private_export_process::run(|| unsafe {
        use otter_core::record_timeline_edits::SegmentOp;
        let dir = Dir::new();
        let movie = apng_speed::solid_movie(
            &dir.0,
            [32, 32],
            30,
            &[(0, [5, 15, 35, 255]), (600, [60, 35, 15, 255])],
            1200,
        );
        let (_, preview) = preview::prepare(movie, &AtomicBool::new(false)).unwrap();
        let s = State::new(preview);
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&s as *const _ as isize),
        )
        .unwrap();
        let _win = crate::desktop::Window(h);
        let ctl = |id| GetDlgItem(Some(h), i32::from(id)).unwrap();
        assert!(GetDlgItem(Some(h), 58).is_err(), "no independent seek bar");
        let edit = ctl(TIMELINE_ID);
        let zoom = ctl(zoom_ui::ID_ZOOM_TRACK);
        let bounds = |w| {
            let mut rc = RECT::default();
            GetWindowRect(w, &mut rc).unwrap();
            rc
        };
        let (video, line, play) = (bounds(ctl(30)), bounds(edit), bounds(ctl(ID_PLAY)));
        assert!(video.bottom <= play.top && play.bottom <= line.top);
        let lower = bounds(zoom);
        assert_eq!(
            (line.left, line.right, line.bottom),
            (lower.left, lower.right, lower.top)
        );
        SetDlgItemTextW(h, 32, w!("100")).unwrap();
        SetDlgItemTextW(h, 34, w!("1100")).unwrap();
        s.plan
            .borrow_mut()
            .upsert_segment(200, 500, SegmentOp::Speed2x)
            .unwrap();
        s.zoom
            .borrow_mut()
            .insert(ZoomSegment {
                start_ms: 300,
                end_ms: 900,
                ..ZoomSegment::ZERO
            })
            .unwrap();
        s.selected_seg.set(Some(0));
        s.selected_zoom.set(Some(0));
        let snapshot = || {
            (
                *s.plan.borrow(),
                *s.zoom.borrow(),
                s.selected_seg.get(),
                s.selected_zoom.get(),
                range(h, &s),
            )
        };
        let before = snapshot();
        let w = line.right - line.left;
        for bar in [edit, zoom] {
            let send = |msg, x| SendMessageW(bar, msg, None, Some(coords(x, 3)));
            send(WM_LBUTTONDOWN, -20);
            assert_eq!(GetCapture(), bar);
            assert_eq!(s.focus.get(), ScrubFocus::Playhead(100));
            send(WM_MOUSEMOVE, w / 2);
            let ScrubFocus::Playhead(t @ 598..=601) = s.focus.get() else {
                panic!("incorrect seek position: {:?}", s.focus.get());
            };
            for track in [edit, zoom] {
                let (_dib, item) = surface(track);
                SendMessageW(
                    track,
                    WM_PRINTCLIENT,
                    Some(WPARAM(item.hDC.0 as usize)),
                    Some(LPARAM(4)),
                );
                let pad = modal_shell::px(track, 6);
                let x = pad + (w - 2 * pad) * t as i32 / 1200;
                let accent =
                    modal_shell::bgr(crate::desktop::strip_theme::current().colors().accent);
                for y in 0..item.rcItem.bottom {
                    assert_eq!(GetPixel(item.hDC, x, y), accent, "playhead at {x}, {y}");
                }
            }
            send(WM_LBUTTONUP, w + 20);
            assert!(GetCapture().is_invalid() && !s.playing.get());
            assert_eq!(s.focus.get(), ScrubFocus::Playhead(1099));
            assert_eq!(snapshot(), before);
        }
        let (_dib, item) = surface(ctl(30));
        let preview_pixel = || {
            SendMessageW(
                ctl(30),
                WM_PRINTCLIENT,
                Some(WPARAM(item.hDC.0 as usize)),
                Some(LPARAM(4)),
            );
            GetPixel(item.hDC, item.rcItem.right / 2, item.rcItem.bottom / 2)
        };
        assert_eq!(preview_pixel(), COLORREF(0x3c230f));
        let send = |msg, x| SendMessageW(zoom, msg, None, Some(coords(x, 3)));
        player::toggle_play(h, &s);
        send(WM_LBUTTONDOWN, 0);
        SendMessageW(edit, WM_CANCELMODE, None, None);
        assert_eq!(s.seeking.get(), Some(zoom));
        player::on_play_tick(h, &s);
        assert_eq!(s.focus.get(), ScrubFocus::Playhead(100));
        assert_eq!(preview_pixel(), COLORREF(0x050f23));
        send(WM_LBUTTONUP, 0);
        player::on_play_tick(h, &s);
        assert_eq!(s.focus.get(), ScrubFocus::Playhead(150));
        send(WM_LBUTTONDOWN, w);
        send(WM_CANCELMODE, 0);
        assert!(GetCapture().is_invalid() && s.seeking.get().is_none());
        send(WM_MOUSEMOVE, 0);
        assert_eq!(s.focus.get(), ScrubFocus::Playhead(1099));
        assert_eq!(snapshot(), before);
        SetDlgItemTextW(h, 34, w!("")).unwrap();
        let focus = s.focus.get();
        send(WM_LBUTTONDOWN, w / 2);
        assert_eq!(s.focus.get(), focus);
        assert!(GetCapture().is_invalid());
    });
}

unsafe fn check_chrome(h: HWND) {
    let hit = |pt| SendMessageW(h, WM_NCHITTEST, None, Some(pt)).0 == HTCAPTION as isize;
    let mut win = RECT::default();
    GetWindowRect(h, &mut win).unwrap();
    assert!(hit(coords(win.right - 3, win.bottom - 3)));
    assert!(hit(coords(
        win.right - (win.right - win.left) / 4,
        win.top + 8
    )));
    for (id, expected) in [
        (layout::ID_METADATA, true),
        (38, true),
        (beautify_ui::PIP_LABEL, true),
        (49, true),
        (modal_shell::CLOSE_ID, false),
        (ID_PLAY, false),
        (ID_FILENAME, false),
        (zoom_ui::ID_ZOOM_RIGHT, false),
        (TIMELINE_ID, false),
        (zoom_ui::ID_ZOOM_TRACK, false),
        (beautify_ui::ID_PIP_SIZE, false),
    ] {
        let mut rc = RECT::default();
        GetWindowRect(GetDlgItem(Some(h), i32::from(id)).unwrap(), &mut rc).unwrap();
        assert_eq!(
            hit(coords(
                i32::midpoint(rc.left, rc.right),
                i32::midpoint(rc.top, rc.bottom)
            )),
            expected,
            "control {id}"
        );
    }
}

#[test]
fn camera_drag_size_reset_and_export_without_pointer_recording() {
    private_export_process::run(|| unsafe {
        let dir = Dir::new();
        let stop = AtomicBool::new(false);
        let cam = [28, 194, 82, 255];
        let screen = [60, 30, 10, 255];
        let mut writer = WebcamOverlayWriter::start(&dir.0, 32, &stop).unwrap();
        writer = writer
            .push_owned(
                0,
                1,
                &cam.repeat(32 * 32),
                32,
                Default::default(),
                (1., 1.),
                0,
            )
            .unwrap();
        writer.hide(600).unwrap();
        writer = writer
            .push_owned(
                607,
                1,
                &cam.repeat(32 * 32),
                32,
                Default::default(),
                (1., 1.),
                0,
            )
            .unwrap();
        let movie = apng_speed::solid_movie(
            &dir.0,
            [960, 540],
            30,
            &[(0, screen), (700, [40, 20, 15, 255])],
            1000,
        )
        .with_auto_zoom_meta(false, false, None, writer.finish().unwrap());
        let (mut movie, preview) = preview::prepare(movie, &stop).unwrap();
        assert!(preview.pointer_log.is_none() && !preview.auto_zoom_enabled);
        assert!(preview.webcam_at(599).is_some() && preview.webcam_at(600).is_none());
        assert!(preview.webcam_at(606).is_none() && preview.webcam_at(607).is_some());
        let s = State::new(preview);
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&s as *const _ as isize),
        )
        .unwrap();
        let _win = crate::desktop::Window(h);
        check_chrome(h);
        let ctl = |id: u16| GetDlgItem(Some(h), i32::from(id)).unwrap();
        let pv = ctl(30);
        let slider = ctl(beautify_ui::ID_PIP_SIZE);
        let reset = ctl(beautify_ui::ID_PIP_RESET);
        let click = |id| {
            SendMessageW(
                h,
                WM_COMMAND,
                Some(WPARAM(usize::from(id))),
                Some(LPARAM(ctl(id).0 as isize)),
            );
        };
        assert!(IsWindowEnabled(slider).as_bool() && !IsWindowEnabled(reset).as_bool());
        let send = |msg, pt| {
            SendMessageW(pv, msg, None, Some(pt));
        };
        let initial = repaint(h, pv, &s);
        let [x, y, d, _] = initial.pip.unwrap().rect;
        let r = initial.display;
        let center = coords(
            r.left + (x + d / 2) * (r.right - r.left) / initial.canvas[0] as i32,
            r.top + (y + d / 2) * (r.bottom - r.top) / initial.canvas[1] as i32,
        );
        let top_left = coords(r.left - 30, r.top - 30);
        let z = ZoomSegment {
            start_ms: 0,
            end_ms: 900,
            ..ZoomSegment::ZERO
        };
        s.selected_zoom.set(s.zoom.borrow_mut().insert(z));
        send(WM_LBUTTONDOWN, center);
        assert_eq!(GetCapture(), pv);
        send(WM_MOUSEMOVE, top_left);
        assert_eq!(s.pip_edit.get().anchor, Some((0., 0.)));
        ReleaseCapture().unwrap();
        assert_eq!(s.pip_edit.get(), PipEdit::default());
        send(WM_LBUTTONDOWN, center);
        send(WM_LBUTTONUP, top_left);
        assert_eq!(s.zoom.borrow().segments(), &[z]);
        assert_eq!(s.pip_edit.get().anchor, Some((0., 0.)));
        assert!(IsWindowEnabled(reset).as_bool());
        let moved = repaint(h, pv, &s);
        assert_eq!(moved.pip.unwrap().rect[..2], [0, 0]);
        let focus = coords(
            r.left + (r.right - r.left) * 3 / 4,
            r.top + (r.bottom - r.top) / 2,
        );
        send(WM_LBUTTONDOWN, focus);
        send(WM_LBUTTONUP, focus);
        assert!(s.zoom.borrow().segments()[0].focus_x > 0.6);
        click(zoom_ui::ID_ZOOM_CLEAR);
        SendMessageW(slider, WM_KEYDOWN, Some(WPARAM(0x23)), None);
        assert_eq!(s.pip_edit.get().size_percent, 200);
        assert!(!s.beautify.get().enabled);
        assert_eq!(
            read_item_string(h, i32::from(beautify_ui::PIP_VALUE)),
            "200%"
        );
        click(beautify_ui::ID_PIP_RESET);
        assert_eq!(s.pip_edit.get(), PipEdit::default());
        assert_eq!(repaint(h, pv, &s).pip, initial.pip);
        send(WM_LBUTTONDOWN, center);
        send(WM_LBUTTONUP, top_left);
        SendMessageW(slider, WM_KEYDOWN, Some(WPARAM(0x24)), None);
        let final_map = repaint(h, pv, &s);
        let [a, b, new_d, _] = final_map.pip.unwrap().rect;
        assert_eq!((a, b), (0, 0));
        assert!(new_d.abs_diff(d / 2) <= 1);
        crate::desktop::modal_bitmap_fixture::print(h, "recording-studio-camera");
        confirm_button(h);
        let choice = s.choice.get().unwrap();
        assert_eq!(
            choice.pip_edit,
            PipEdit {
                anchor: Some((0., 0.)),
                size_percent: 50
            }
        );
        let mut fx = render::FrameEffectPipeline::new(
            None,
            [960, 540],
            choice.effects(false),
            None,
            None,
            movie.take_webcam_overlay(),
            true,
            &stop,
        )
        .unwrap();
        let pixels = screen.repeat(960 * 540).into();
        let out = fx.apply(&pixels, 0, &stop).unwrap();
        let mid = (960 + 1) * new_d as usize * 4;
        assert_eq!(&out[mid..mid + 4], &cam);
        let old_mid = ((y + d / 2) * 2 * 960 + (x + d / 2) * 2) as usize * 4;
        assert_eq!(&out[old_mid..old_mid + 4], &screen);
        assert_eq!(
            &fx.apply(&pixels, 600, &stop).unwrap()[mid..mid + 4],
            &screen
        );
        assert_eq!(&fx.apply(&pixels, 607, &stop).unwrap()[mid..mid + 4], &cam);
    });
}
