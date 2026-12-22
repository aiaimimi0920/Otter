//! Integration tests for W3-2 Auto-Zoom + Smooth Cursor + single-bake Video Beautify export
//! across MP4 / WebP / GIF / APNG, memory budget release, and 1-frame cancel abort.
use super::*;
use otter_core::{
    record_auto_zoom::{ZoomPlan, ZoomSegment},
    record_burnin_model::RippleButton,
    record_pointer_log::PointerLog,
    record_video_beautify::VideoBeautifyConfig,
    wave3_prefs::VideoAspectRatio,
};
use otter_runtime::record_session::{webcam_track::WebcamOverlayWriter, Session};
use std::{
    fs,
    path::{Path, PathBuf},
};
use windows::Win32::System::Com::CoCreateGuid;

struct TempDir(PathBuf, #[allow(dead_code)] Vec<fs::File>);
impl TempDir {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let pins = crate::install_file_leases::shared_directories(root).unwrap();
        let p = root.join(format!("record-w32-test-{:?}", unsafe {
            CoCreateGuid().unwrap()
        }));
        fs::create_dir(&p).unwrap();
        Self(p, pins)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn synthetic_stage(dir: &TempDir, stop: &AtomicBool) -> Recording {
    let (w, h) = (96u16, 72u16);
    let mut s = Session::start(&dir.0, [w, h], 15, 2_500, 4 << 20, 0, stop).unwrap();
    for i in 0..6u32 {
        let t = u64::from(i * 320);
        let c = (i * 30) as u8;
        s = s
            .tick(t, || {
                let mut px = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
                for y in 0..h {
                    for x in 0..w {
                        px.extend_from_slice(&[
                            (x as u8).wrapping_add(c),
                            (y as u8).wrapping_add(c / 2),
                            180,
                            255,
                        ]);
                    }
                }
                Ok(px.into())
            })
            .unwrap();
    }
    let mut log = PointerLog::new([u32::from(w), u32::from(h)]);
    log.push_sample(0, 12.0, 12.0);
    log.push_sample(600, 72.0, 50.0);
    log.push_click(600, 72.0, 50.0, RippleButton::Left, true);
    log.push_sample(1400, 30.0, 25.0);
    log.push_click(1400, 30.0, 25.0, RippleButton::Left, true);
    let webcam = WebcamOverlayWriter::start(&dir.0, 32, stop)
        .unwrap()
        .push_owned(
            0,
            1,
            &[22, 193, 84, 255].repeat(32 * 32),
            32,
            Default::default(),
            (1., 1.),
            0,
        )
        .unwrap()
        .finish()
        .unwrap();
    s.finish(2_000)
        .unwrap()
        .with_auto_zoom_meta(true, true, Some(log), webcam)
}

#[test]
fn webcam_playback_tracks_merged_frames_and_trimmed_source_time() {
    use otter_core::record_timeline_edits::TimelinePlan;
    let dir = TempDir::new();
    let stop = AtomicBool::new(false);
    let mut writer = WebcamOverlayWriter::start(&dir.0, 32, &stop).unwrap();
    for (seq, blue) in [(1, 40u8), (2, 40), (3, 220)] {
        writer = writer
            .push_owned(
                seq * 100,
                u64::from(seq),
                &[blue, 80, 130, 255].repeat(32 * 32),
                32,
                Default::default(),
                (0.5, 0.5),
                0,
            )
            .unwrap();
    }
    writer.hide(350).unwrap();
    writer.hide(360).unwrap();
    writer = writer
        .push_owned(
            380,
            3,
            &[17, 80, 130, 255].repeat(32 * 32),
            32,
            Default::default(),
            (0.5, 0.5),
            0,
        )
        .unwrap();
    let track = writer.finish().unwrap().unwrap();
    assert!(track.stamp_at(370).is_none());
    assert_eq!(track.stamp_at(380).unwrap().frame_idx, 2);
    assert!(track.stamp_at(99).is_none());
    assert_eq!(
        [100, 200, 300].map(|t| track.stamp_at(t).unwrap().frame_idx),
        [0, 0, 1]
    );
    let pieces = TimelinePlan::new(150, 410).piecewise_pieces();
    let mut player = webcam_playback::Playback::new(track, pieces).unwrap();
    for (t, blue) in [
        (0, 40),
        (149, 40),
        (150, 220),
        (200, 0),
        (229, 0),
        (230, 17),
    ] {
        let mut output = vec![0; 320 * 240 * 4];
        let sample = player.at(t, &stop).unwrap();
        if blue == 0 {
            assert!(sample.is_none(), "camera off at {t}");
            continue;
        }
        sample
            .unwrap()
            .paint(&mut output, [320, 240], [320, 240], 1., PipEdit::default())
            .unwrap();
        assert!(
            output.chunks_exact(4).any(|p| p[..3] == [blue, 80, 130]),
            "time {t}"
        );
    }
}

#[test]
fn exports_auto_zoom_smooth_cursor_and_beautify_across_all_formats() {
    let dir = TempDir::new();
    let base_used = otter_runtime::pixels::used();
    {
        let stop = AtomicBool::new(false);
        let (_, mut p) = preview::prepare(synthetic_stage(&dir, &stop), &stop).unwrap();
        assert!(p.webcam_at(0).is_some());
        let mut log = PointerLog::new([96, 72]);
        log.push_click(600, 72., 50., RippleButton::Right, true);
        p.pointer_log = Some(log);
        let s = State::new(p);
        assert!(s.zoom.borrow().is_empty());
        assert!(zoom_ui::handle_command(&s, zoom_ui::ID_ZOOM_AUTO));
        assert!(s.zoom.borrow().is_empty());
        assert!(zoom_ui::handle_command(&s, zoom_ui::ID_ZOOM_RIGHT));
        assert_eq!(s.zoom.borrow().len(), 1);
        assert!(zoom_ui::handle_command(&s, zoom_ui::ID_ZOOM_CLEAR));
        assert!(s.zoom.borrow().is_empty());
        zoom_ui::handle_command(&s, zoom_ui::ID_ZOOM_RIGHT);
        s.zoom.borrow_mut().set_focus(0, 0.2, 0.3);
        let edited = *s.zoom.borrow();
        zoom_ui::handle_command(&s, zoom_ui::ID_ZOOM_RIGHT);
        assert_eq!(
            *s.zoom.borrow(),
            edited,
            "preserve manually retargeted zoom"
        );
        assert!(beautify_ui::handle_command(&s, beautify_ui::ID_PIP_SHRINK));
        assert!(!s.pip_shrink.get());
    }
    let zoom = ZoomPlan::from_segments(&[ZoomSegment {
        start_ms: 300,
        end_ms: 1_500,
        scale: 1.8,
        focus_x: 0.75,
        focus_y: 0.65,
    }]);
    let beautify = VideoBeautifyConfig {
        enabled: true,
        preset: 1,
        aspect_ratio: VideoAspectRatio::Ratio16x9,
        corner_radius: 8,
        padding: 12,
        shadow: 40,
        smooth_cursor: true,
    };
    for fmt in [Format::Webp, Format::Apng, Format::Gif, Format::Mp4] {
        let stop = AtomicBool::new(false);
        let movie = synthetic_stage(&dir, &stop);
        let out_path = dir.0.join(format!("out.{}", fmt.extension()));
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&out_path)
            .unwrap();
        let mut choice = Choice::full(fmt);
        choice.zoom = zoom;
        choice.beautify = beautify;
        choice.pip_edit = PipEdit {
            anchor: Some((0., 0.)),
            size_percent: 50,
        };
        codec::encode(movie, &mut file, choice, &stop).unwrap();
        assert!(
            file.metadata().unwrap().len() > 64,
            "empty output for {fmt:?}"
        );
    }
    assert_eq!(
        otter_runtime::pixels::used(),
        base_used,
        "pixel budget leaked"
    );
}

#[test]
fn export_cancels_immediately_and_releases_pixel_budget() {
    let dir = TempDir::new();
    let base_used = otter_runtime::pixels::used();
    let stop = AtomicBool::new(false);
    let movie = synthetic_stage(&dir, &stop);
    let out_path = dir.0.join("cancel.webp");
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&out_path)
        .unwrap();
    stop.store(true, Ordering::Release);
    let mut choice = Choice::full(Format::Webp);
    choice.beautify.enabled = true;
    assert!(codec::encode(movie, &mut file, choice, &stop).is_err());
    assert_eq!(
        otter_runtime::pixels::used(),
        base_used,
        "cancel leaked budget"
    );
}

#[test]
fn hud_auto_zoom_and_direct_mp4_are_mutually_exclusive() {
    let hud = hud::Hud {
        hint: Default::default(),
        window: None,
        rect: RECT {
            left: 100,
            top: 100,
            right: 500,
            bottom: 400,
        },
        work: RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        },
        launch: Box::new(|_, _, _| panic!("must not launch")),
        flags: Default::default(),
        fps: Cell::new(30),
        last_status: Cell::new(None),
        closing: Cell::new(false),
        job: Default::default(),
        output: Default::default(),
        ui: Default::default(),
    };
    unsafe {
        let win = crate::desktop::Window(
            CreateDialogIndirectParamW(
                None,
                hud::template().as_ptr().cast(),
                None,
                Some(hud::proc),
                LPARAM(&hud as *const _ as isize),
            )
            .unwrap(),
        );
        let auto_btn = GetDlgItem(Some(win.0), 40).unwrap();
        let direct_btn = GetDlgItem(Some(win.0), 28).unwrap();
        SendMessageW(
            win.0,
            WM_COMMAND,
            Some(WPARAM(40)),
            Some(LPARAM(auto_btn.0 as isize)),
        );
        assert!(hud.flags.auto_zoom_enabled.load(Ordering::Acquire));
        assert!(!hud.flags.direct_mp4.load(Ordering::Acquire));
        // Enabling Direct MP4 automatically turns Auto-Zoom off.
        SendMessageW(
            win.0,
            WM_COMMAND,
            Some(WPARAM(28)),
            Some(LPARAM(direct_btn.0 as isize)),
        );
        assert!(hud.flags.direct_mp4.load(Ordering::Acquire));
        assert!(!hud.flags.auto_zoom_enabled.load(Ordering::Acquire));
        // Enabling Auto-Zoom automatically switches back to editable mode.
        SendMessageW(
            win.0,
            WM_COMMAND,
            Some(WPARAM(40)),
            Some(LPARAM(auto_btn.0 as isize)),
        );
        assert!(hud.flags.auto_zoom_enabled.load(Ordering::Acquire));
        assert!(!hud.flags.direct_mp4.load(Ordering::Acquire));
    }
}
