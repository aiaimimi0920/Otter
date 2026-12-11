//! Hidden HWNDs and actual workers/PNGs/locks; replace only the final OLE call, without real keyboard/mouse injection or system clipboard access.
use super::*;
use std::{
    fs,
    time::{Duration, Instant},
};
use windows::core::w;
#[path = "drag_cancel_tests.rs"]
mod cancel_tests;
#[path = "drag_selection_tests.rs"]
mod selection_tests;
struct Fixture {
    root: PathBuf,
    hwnd: HWND,
}
impl Fixture {
    unsafe fn new() -> Self {
        let root = crate::test_temp_root().join(format!(
            "otter-drag-input-{:?}",
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        ));
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("drag test"),
            WS_OVERLAPPED,
            0,
            0,
            10,
            10,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        Self { root, hwnd }
    }
    fn files(&self) -> Vec<PathBuf> {
        let cache = self.root.join("clipboard_cache");
        if !cache.exists() {
            return vec![];
        }
        fs::read_dir(cache)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
            .collect()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
        let cache = self.root.join("clipboard_cache");
        if cache.exists() {
            for entry in fs::read_dir(&cache).unwrap() {
                fs::remove_file(entry.unwrap().path()).unwrap();
            }
            fs::remove_dir(cache).unwrap();
        }
        if self.root.exists() {
            fs::remove_dir(&self.root).unwrap();
        }
    }
}
fn state() -> State {
    State::new(
        Some(crate::desktop::image::Image {
            width: 2,
            height: 2,
            pixels: vec![255; 16].into(),
        }),
        true,
    )
    .unwrap()
}
fn wait(state: &State) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !state
        .drag
        .pending
        .borrow()
        .as_ref()
        .unwrap()
        .job
        .is_finished()
    {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn threshold_handles_negative_coordinates_and_does_not_treat_click_as_drag() {
    assert!(!crossed((-10, -20), (-7, -17), (4, 4)));
    assert!(crossed((-10, -20), (-6, -20), (4, 4)));
    assert!(crossed((-10, -20), (-10, -24), (4, 4)));
    assert!(!crossed((0, 0), (0, 0), (0, 0)));
    assert_eq!(
        point(LPARAM(((0xfffeu32 << 16) | 0xffff) as isize)),
        (-1, -2)
    );
}

#[test]
fn drag_gesture_does_not_steal_shift_from_selection_or_drawing_tools() {
    let state = state();
    assert!(can_begin(&state));
    {
        let mut canvas = state.canvas.borrow_mut();
        canvas.select_tool(crate::editor::Tool::Select);
        canvas.selection_enabled = false;
    }
    assert!(
        can_begin(&state),
        "quiet selection permits the same pin drag as Pan"
    );
    state.canvas.borrow_mut().crop_mode = true;
    assert!(!can_begin(&state));
    state.canvas.borrow_mut().crop_mode = false;
    state.canvas.borrow_mut().selection_enabled = true;
    for tool in [
        crate::editor::Tool::Select,
        crate::editor::Tool::Brush,
        crate::editor::Tool::Rectangle,
        crate::editor::Tool::Text,
    ] {
        state.canvas.borrow_mut().select_tool(tool);
        assert!(!can_begin(&state));
    }
    state
        .canvas
        .borrow_mut()
        .select_tool(crate::editor::Tool::Pan);
    assert!(can_begin(&state));
}

#[test]
fn default_drag_name_reaches_the_published_file_not_a_cache_uuid() {
    unsafe {
        let fixture = Fixture::new();
        let mut state = state();
        state.unit_id = crate::workspace_id::UnitId::parse("drag-unit-1234").unwrap();
        start(fixture.hwnd, &state, Ok(fixture.root.clone())).unwrap();
        wait(&state);
        let mut published = None;
        finish::poll_using(fixture.hwnd, &state, true, |path, _| {
            let name = path.file_stem().unwrap().to_str().unwrap();
            let fields: Vec<_> = name.split('_').collect();
            assert_eq!(fields.len(), 4);
            assert_eq!(&fields[..2], &["image", "1234"]);
            assert_eq!((fields[2].len(), fields[3].len()), (8, 8));
            assert!(fields[2..]
                .iter()
                .all(|field| field.bytes().all(|byte| byte.is_ascii_digit())));
            assert_eq!(path.extension().unwrap(), "png");
            published = Some(path);
            Ok(())
        });
        assert_eq!(
            fixture.files(),
            [published.expect("drag transport was not called")]
        );
    }
}

#[test]
fn frozen_drag_pattern_publishes_once_with_no_ui_borrows_and_protects_source_during_ole() {
    unsafe {
        let fixture = Fixture::new();
        let state = state();
        state.naming.borrow_mut().drag_export_pattern = "拖出_{kind}_{width}x{height}".into();
        state.naming.borrow_mut().sticker_save_pattern = "wrong-save".into();
        state.naming.borrow_mut().clipboard_file_pattern = "wrong-copy".into();
        start(fixture.hwnd, &state, Ok(fixture.root.clone())).unwrap();
        state.naming.borrow_mut().drag_export_pattern = "changed".into();
        wait(&state);
        let mut count = 0;
        finish::poll_using(fixture.hwnd, &state, true, |path, signal| {
            count += 1;
            assert_eq!(path.file_name().unwrap(), "拖出_image_2x2.png");
            assert!(state.file_dialog.get());
            assert!(state.drag.pending.borrow_mut().is_none());
            assert!(state.canvas.try_borrow_mut().is_ok());
            assert!(!signal.load(Ordering::Acquire));
            assert!(std::fs::OpenOptions::new().write(true).open(&path).is_err());
            assert!(std::fs::OpenOptions::new()
                .write(true)
                .open(fixture.root.join("clipboard_cache/cache.lock"))
                .is_err());
            assert!(
                dispatch(fixture.hwnd, &state, WM_COMMAND, WPARAM(0x1040), LPARAM(0)).is_some()
            );
            dispatch(fixture.hwnd, &state, WM_CANCELMODE, WPARAM(0), LPARAM(0));
            assert!(signal.load(Ordering::Acquire));
            Ok(())
        });
        assert_eq!(count, 1);
        assert!(state.drag.active.borrow().is_none());
        assert!(!state.file_dialog.get());
        assert_eq!(fixture.files().len(), 1);
        finish::poll_using(fixture.hwnd, &state, true, |_, _| panic!("publish twice"));
    }
}

#[test]
fn released_button_stale_document_modal_and_closed_window_never_publish() {
    unsafe {
        for mode in 0..4 {
            let fixture = Fixture::new();
            let state = state();
            start(fixture.hwnd, &state, Ok(fixture.root.clone())).unwrap();
            wait(&state);
            match mode {
                1 => state.canvas.borrow_mut().normal_opacity = 0.5,
                2 => state.file_dialog.set(true),
                3 => {
                    DestroyWindow(fixture.hwnd).unwrap();
                }
                _ => (),
            }
            finish::poll_using(fixture.hwnd, &state, mode != 0, |_, _| {
                panic!("stale drag published")
            });
            assert!(state.drag.pending.borrow().is_none());
            assert!(fixture.files().is_empty());
        }
    }
}

#[test]
fn mouse_release_and_close_reclaim_pending_work_without_calling_ole() {
    unsafe {
        for message in [WM_LBUTTONUP, WM_CLOSE, WM_CANCELMODE, WM_CAPTURECHANGED] {
            let fixture = Fixture::new();
            let state = state();
            start(fixture.hwnd, &state, Ok(fixture.root.clone())).unwrap();
            wait(&state);
            dispatch(fixture.hwnd, &state, message, WPARAM(0), LPARAM(0));
            assert!(state.drag.pending.borrow().is_none());
            assert!(fixture.files().is_empty());
        }
    }
}

#[test]
fn transport_failure_releases_modal_and_file_guard_but_retains_published_cache() {
    unsafe {
        let fixture = Fixture::new();
        let state = state();
        start(fixture.hwnd, &state, Ok(fixture.root.clone())).unwrap();
        wait(&state);
        let mut failed = None;
        finish::poll_using(fixture.hwnd, &state, true, |path, _| {
            assert!(state.file_dialog.get());
            failed = Some(path);
            Err("injected transport failure".into())
        });
        assert!(!state.file_dialog.get());
        assert!(state.drag.active.borrow().is_none());
        let files = fixture.files();
        let failed = failed.expect("drag transport was not called");
        assert_eq!(files, [failed.clone()]);
        // The transport's read-only guard disallows write sharing but permits deletion.
        fs::OpenOptions::new().write(true).open(failed).unwrap();
    }
}

#[test]
fn ctrl_c_during_active_ole_drag_cancels_transport_and_starts_copy_after_modal_guard_drops() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        struct Restore([u8; 256]);
        impl Drop for Restore {
            fn drop(&mut self) {
                unsafe { SetKeyboardState(&self.0).unwrap() };
            }
        }
        let mut original = [0u8; 256];
        GetKeyboardState(&mut original).unwrap();
        let _restore = Restore(original);
        let mut ctrl = [0u8; 256];
        ctrl[VK_CONTROL.0 as usize] = 0x80;
        SetKeyboardState(&ctrl).unwrap();

        for (repeat, expect_copy) in [(true, false), (false, true)] {
            let fixture = Fixture::new();
            let state = state();
            start(fixture.hwnd, &state, Ok(fixture.root.clone())).unwrap();
            wait(&state);
            finish::poll_using(fixture.hwnd, &state, true, |_, signal| {
                assert!(state.file_dialog.get());
                let lp = LPARAM(if repeat { 1 << 30 } else { 0 });
                assert!(dispatch(fixture.hwnd, &state, WM_KEYDOWN, WPARAM(0x43), lp).is_some());
                assert!(
                    signal.load(Ordering::Acquire),
                    "Ctrl+C must cancel active OLE drag"
                );
                assert!(
                    state.copy_job.borrow().is_none(),
                    "copy must wait until OLE modal guard drops"
                );
                Ok(())
            });
            assert!(!state.file_dialog.get());
            assert_eq!(
                state.copy_job.borrow().is_some(),
                expect_copy,
                "repeat={repeat}"
            );
            crate::desktop::copy_job::cancel(&state);
        }
    });
}
