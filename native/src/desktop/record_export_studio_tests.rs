//! Exercise modeless studio ownership and real hotkey admission on a private desktop.
use super::codec::Format;
use super::export_dialog::{layout::ID_FILENAME, State, USER};
use super::*;
use crate::capture_job::CaptureJob;
use crate::desktop::{global_capture, State as Host, Window};
use otter_record_ui::private_export_process;
use otter_runtime::record_session::Session;
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use windows::Win32::System::Com::CoCreateGuid;
use windows::Win32::UI::Input::KeyboardAndMouse::{IsWindowEnabled, VK_ESCAPE};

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
unsafe fn confirm_button(h: HWND) {
    let button = GetDlgItem(Some(h), 1).unwrap();
    SendMessageW(
        h,
        WM_COMMAND,
        Some(WPARAM(1)),
        Some(LPARAM(button.0 as isize)),
    );
}

const REGION: RECT = RECT {
    left: 40,
    top: 50,
    right: 380,
    bottom: 320,
};

unsafe fn open(host: &Host, dir: &Dir) -> HWND {
    let stop = AtomicBool::new(false);
    let (recording, preview) = preview::prepare(movie(dir, &stop), &stop).unwrap();
    with_recording(host, |_| {
        assert!(host.capture_active.get() && host.modals.blocked());
        host.record_studio
            .open(host, recording, preview, REGION)
            .unwrap();
    });
    let hwnd = host
        .record_studio
        .hwnd()
        .expect("recording handed to studio");
    assert!(IsWindowVisible(hwnd).as_bool());
    assert_eq!(
        GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize,
        0
    );
    let mut affinity = u32::MAX;
    GetWindowDisplayAffinity(hwnd, &mut affinity).unwrap();
    assert_eq!(affinity, WDA_NONE.0, "the studio must be visible to Ctrl+1");
    assert!(capture_input::exclusive_available(host));
    hwnd
}

unsafe fn capture_owner() -> Window {
    Window(
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("capture host"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        )
        .unwrap(),
    )
}

#[test]
fn modeless_studio_accepts_ctrl_1_and_only_routes_its_own_keys() {
    private_export_process::run(|| unsafe {
        let dir = Dir::new();
        let host = Host::new(None, false).unwrap();
        host.modals.register(&host.file_dialog);
        let owner = capture_owner();
        global_capture::update(&host, true, |_, _| Ok(())).unwrap();
        let h = open(&host, &dir);
        let studio = &host.record_studio;
        assert!(IsWindowEnabled(owner.0).as_bool());
        let mut commands = Vec::new();
        let trigger =
            || global_capture::dispatch_primary_for_test(owner.0, &host, |cmd| commands.push(cmd));
        let mut trigger = trigger;
        trigger();
        {
            let _modal = file_dialog::Guard::begin(&host.file_dialog).unwrap();
            trigger();
        }
        trigger();
        assert_eq!(commands, [capture_input::DEFAULT; 2]);
        with_recording(&host, |_| panic!("must not replace the unsaved recording"));
        assert_eq!(studio.hwnd(), Some(h));
        let mut key = MSG {
            hwnd: owner.0,
            message: WM_KEYDOWN,
            wParam: WPARAM(VK_ESCAPE.0 as usize),
            ..Default::default()
        };
        assert!(!studio.translate(&key));
        global_capture::update(&host, false, |_, _| Ok(())).unwrap();
        drop(owner);
        assert!(IsWindow(Some(h)).as_bool());
        key.hwnd = GetDlgItem(Some(h), i32::from(ID_FILENAME)).unwrap();
        assert!(studio.translate(&key));
        assert!(studio.finished());
        studio
            .settle_with(&host, |_, _, _| panic!("Escape exported a recording"))
            .unwrap();
        assert!(!studio.occupied());
        let second = open(&host, &dir);
        studio.shutdown();
        assert!(!IsWindow(Some(second)).as_bool() && !studio.occupied());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    });
}

#[test]
fn record_capture_ctrl_1_delivers_pin_and_cancels_selection_before_worker_finishes() {
    use crate::desktop::{image::Image, open_job, Apartment};
    use std::{os::windows::io::AsRawHandle, rc::Rc, sync::mpsc::sync_channel};
    private_export_process::run(|| unsafe {
        let _com = Apartment::new().unwrap();
        let dir = Dir::new();
        let host = Host::new(None, false).unwrap();
        let owner = capture_owner();
        host.modals.register(&host.file_dialog);
        global_capture::update(&host, true, |_, _| Ok(())).unwrap();
        let studio = &host.record_studio;
        let work = RECT {
            left: 0,
            top: 0,
            right: 1600,
            bottom: 900,
        };
        let mut strip = hud::prepare(REGION, work, None, host.auto_zoom_prefs.get());
        // Keep real strip commands, worker and recording stage, without installing desktop hooks.
        strip.ui.interactive.set(false);
        let flags = strip.flags.clone();
        let path = dir.0.clone();
        let (first, ready) = sync_channel(1);
        let handle = Rc::new(Cell::new(HANDLE::default()));
        let completion = handle.clone();
        strip.launch = Box::new(move |_, fps, _| {
            let (path, first) = (path.clone(), first.clone());
            let job = CaptureJob::spawn(move |cancel| {
                let s = Session::start(&path, [2, 2], fps, 1000, 4096, 0, cancel).unwrap();
                let s = s.tick(0, || Ok([5, 10, 15, 255].repeat(4).into())).unwrap();
                let (resume, wait) = sync_channel(1);
                first.send(resume).unwrap();
                wait.recv_timeout(Duration::from_secs(10)).unwrap();
                let s = s
                    .tick(150, || Ok([20, 40, 60, 255].repeat(4).into()))
                    .unwrap();
                s.finish(300).map_err(|e| e.to_string())
            })?;
            completion.set(HANDLE(job.completion_handle().unwrap().as_raw_handle()));
            Ok(job)
        });
        with_recording(&host, |icons| {
            studio.recorder.open(&host, strip, icons).unwrap()
        });
        let h = studio.hwnd().unwrap();
        hints::protected(h).unwrap();
        let press = |id: i32| {
            SendMessageW(
                h,
                WM_COMMAND,
                Some(WPARAM(id as usize)),
                Some(LPARAM(GetDlgItem(Some(h), id).unwrap().0 as isize)),
            );
        };
        let reject = || {
            global_capture::dispatch_primary_for_test(owner.0, &host, |_| {
                panic!("busy picker admitted Ctrl+1")
            })
        };
        reject();
        press(12);
        let resume = ready.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(IsWindowEnabled(owner.0).as_bool() && capture_input::exclusive_available(&host));
        with_recording(&host, |_| panic!("second recording admitted"));
        for deliver in [false, true] {
            let mut count = 0;
            global_capture::dispatch_primary_for_test(owner.0, &host, |cmd| {
                assert_eq!(cmd, capture_input::DEFAULT);
                count += 1;
                let _capture = file_dialog::Guard::begin(&host.capture_active).unwrap();
                let _dialog = file_dialog::Guard::begin(&host.file_dialog).unwrap();
                reject();
                capture_input::run_destination(owner.0, &host, true, || {
                    Ok(deliver.then(|| Image {
                        width: 1,
                        height: 1,
                        pixels: vec![9, 8, 7, 255].into(),
                    }))
                })
                .unwrap();
            });
            assert_eq!(count, 1);
            open_job::finish(owner.0, &host, true);
            if deliver {
                let pins = host.new_pin.take().unwrap();
                assert_eq!(pins.len(), 1);
                assert_eq!(pins[0].image.pixels.as_ref(), &[9, 8, 7, 255]);
            } else {
                assert!(host.new_pin.borrow().is_none());
            }
            assert!(!flags.finish.load(Ordering::Acquire) && !flags.pause.load(Ordering::Acquire));
            assert_eq!(studio.hwnd(), Some(h));
        }
        press(13);
        assert!(flags.finish.load(Ordering::Acquire));
        resume.send(()).unwrap();
        assert_eq!(
            windows::Win32::System::Threading::WaitForSingleObject(handle.get(), 5000),
            WAIT_OBJECT_0
        );
        {
            let _capture = file_dialog::Guard::begin(&host.capture_active).unwrap();
            SendMessageW(h, WM_TIMER, Some(WPARAM(hud::TIMER)), None);
            studio.recorder.settle(owner.0, &host).unwrap();
            assert!(studio.finished() && studio.hwnd().is_none());
        }
        studio.recorder.settle(owner.0, &host).unwrap();
        let editor = studio
            .hwnd()
            .expect("deferred recording handed off to studio");
        let state = &*(GetWindowLongPtrW(editor, USER) as *const State);
        assert_eq!(&state.preview.at(0).pixels[..4], &[5, 10, 15, 255]);
        assert_eq!(&state.preview.at(150).pixels[..4], &[20, 40, 60, 255]);
        studio.shutdown();
        global_capture::update(&host, false, |_, _| Ok(())).unwrap();
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    });
}

#[test]
fn studio_delivery_survives_origin_close_and_commits_once_after_modal() {
    private_export_process::run(|| unsafe {
        let dir = Dir::new();
        let source = Host::new(None, false).unwrap();
        source.modals.register(&source.file_dialog);
        let mut host = Host::new(None, false).unwrap();
        host.record_studio = source.record_studio.clone();
        host.modals = source.modals.clone();
        host.modals.register(&host.file_dialog);
        host.auto_zoom_prefs = source.auto_zoom_prefs.clone();
        let h = open(&source, &dir);
        drop(source);
        let studio = &host.record_studio;
        let mut prefs = host.auto_zoom_prefs.get();
        prefs.smooth_cursor = !prefs.smooth_cursor;
        host.auto_zoom_prefs.set(prefs);
        SetDlgItemTextW(h, i32::from(ID_FILENAME), w!("Studio_Test")).unwrap();
        let preset = GetDlgItem(Some(h), 76).unwrap();
        SendMessageW(
            h,
            WM_COMMAND,
            Some(WPARAM(76)),
            Some(LPARAM(preset.0 as isize)),
        );
        confirm_button(h);
        assert!(!IsWindow(Some(h)).as_bool() && studio.finished());
        assert!(!studio.close_for_exit(), "cannot lose an accepted export");
        {
            let _modal = file_dialog::Guard::begin(&host.file_dialog).unwrap();
            studio
                .settle_with(&host, |_, _, _| panic!("delivery reentered picker"))
                .unwrap();
        }
        let mut delivered = 0;
        for _ in 0..2 {
            studio
                .settle_with(&host, |region, movie, d| {
                    assert_eq!(region, REGION);
                    assert!(movie.encoded_len() > 0 && host.modals.blocked());
                    assert_eq!(d.stem, "Studio_Test");
                    assert!(d.folder.is_none() && d.choice.format == Format::Mp4);
                    assert_eq!(d.choice.beautify.preset, 4);
                    delivered += 1;
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(delivered, 1);
        assert_eq!(
            host.auto_zoom_prefs.get().smooth_cursor,
            prefs.smooth_cursor
        );
        assert_eq!(host.auto_zoom_prefs.get().beautify_preset, 4);
        assert!(host.wave3_prefs_update_requested.get() && !host.modals.blocked());
        let next = open(&host, &dir);
        assert!(studio.close_for_exit());
        assert!(!IsWindow(Some(next)).as_bool());
        studio.shutdown();
    });
}
