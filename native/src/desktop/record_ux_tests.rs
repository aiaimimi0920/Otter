//! Desktop UI/UX & delivery regressions for Item 7 (Region Recording 2.0):
//! frame presets & clamping, countdown exclusion/cancel, mini-pill collapse state,
//! right-handle player scrub, and default-saved atomic delivery.
use super::*;
use crate::desktop::{
    modal_shell, overlay_board_dock::DockEdge,
    workspace_window_fixture::with_private_input_desktop, Window,
};
use otter_core::record_frame_presets::FramePreset;
use otter_runtime::record_session::Session;
use std::{cell::Cell, fs, path::PathBuf};

pub(super) struct TempDir(pub(super) PathBuf);
impl TempDir {
    pub(super) fn new(prefix: &str) -> Self {
        let dir = crate::test_temp_root().join(format!("{prefix}-{:?}", unsafe {
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        }));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) unsafe fn hidden_owner() -> Window {
    Window(
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("ux fixture"),
            WS_POPUP,
            0,
            0,
            16,
            16,
            None,
            None,
            None,
            None,
        )
        .unwrap(),
    )
}

#[test]
fn frame_overlay_edge_pan_and_preset_clamps_within_monitor() {
    with_private_input_desktop(|| unsafe {
        let owner = hidden_owner();
        let monitor = rect(0, 0, 1280, 720);
        let fo = hud::frame::FrameOverlay::spawn(owner.0, rect(100, 100, 700, 500), monitor, true)
            .unwrap();
        for hwnd in [fo.hwnd(), fo.header_hwnd().unwrap()] {
            let mut aff = 0;
            GetWindowDisplayAffinity(hwnd, &mut aff).unwrap();
            assert_eq!(aff, WDA_EXCLUDEFROMCAPTURE.0);
        }
        let header = fo.header_hwnd().unwrap();
        crate::desktop::modal_bitmap_fixture::recording_pair(header, "record-frame-header", true);
        assert_eq!(fo.current_rect(), rect(100, 100, 700, 500));
        fo.apply_preset(FramePreset::FullHd1080);
        let full = fo.current_rect();
        assert!(full.right - full.left <= 1280 && full.bottom - full.top <= 720);
        fo.apply_preset(FramePreset::Ratio1x1);
        let sq = fo.current_rect();
        assert_eq!(sq.right - sq.left, sq.bottom - sq.top);
        assert!(
            sq.left >= monitor.left
                && sq.top >= monitor.top
                && sq.right <= monitor.right
                && sq.bottom <= monitor.bottom
        );
        fo.set_recording_state(true, false);
        assert!(fo.header_hwnd().is_none());
        assert!(!appearance::tracks(header));
        assert_ne!(
            (GetWindowLongPtrW(fo.hwnd(), GWL_EXSTYLE) as u32) & WS_EX_TRANSPARENT.0,
            0
        );
    });
}

#[test]
fn frame_header_never_overlaps_recording_hud_across_region_positions() {
    with_private_input_desktop(|| unsafe {
        let work = rect(0, 0, 1920, 1080);
        for region in [
            rect(300, 260, 900, 700),
            rect(200, 8, 760, 500),
            rect(200, 720, 480, 1072),
            work,
        ] {
            let ui = hud::UiState::default();
            ui.interactive.set(true);
            ui.monitor_bounds.set(Some(work));
            let hud_state = hud::Hud {
                hint: Default::default(),
                launch: Box::new(|_, _, _| Err(io::Error::other("unused"))),
                rect: region,
                window: None,
                work,
                flags: Default::default(),
                fps: Cell::new(30),
                last_status: Cell::new(None),
                closing: Cell::new(false),
                job: Default::default(),
                output: Default::default(),
                ui,
            };
            let h = CreateDialogIndirectParamW(
                None,
                hud::template().as_ptr().cast(),
                None,
                Some(hud::proc),
                LPARAM(&hud_state as *const _ as isize),
            )
            .unwrap();
            let _win = Window(h);
            let hdr = hud_state
                .ui
                .frame_overlay
                .borrow()
                .as_ref()
                .and_then(|f| f.header_hwnd())
                .unwrap();
            let (mut hrc, mut frc, mut inter) = (RECT::default(), RECT::default(), RECT::default());
            GetWindowRect(h, &mut hrc).unwrap();
            GetWindowRect(hdr, &mut frc).unwrap();
            assert!(
                !IntersectRect(&mut inter, &hrc, &frc).as_bool(),
                "HUD {hrc:?} overlapped {frc:?} for {region:?}"
            );
        }
    });
}

#[test]
fn countdown_overlay_enforces_exclude_from_capture_and_cancels_cleanly() {
    with_private_input_desktop(|| unsafe {
        let owner = hidden_owner();
        let ov =
            hud::countdown::CountdownOverlay::spawn(owner.0, rect(100, 100, 500, 400)).unwrap();
        let hwnd = ov.hwnd();
        let mut aff = 0;
        GetWindowDisplayAffinity(hwnd, &mut aff).unwrap();
        assert_eq!(aff, WDA_EXCLUDEFROMCAPTURE.0);
        SendMessageW(hwnd, WM_LBUTTONDOWN, None, None);
        let mut msg = MSG::default();
        let mut saw_cancel = false;
        while PeekMessageW(&mut msg, Some(owner.0), 0, 0, PM_REMOVE).as_bool() {
            if msg.message == hud::countdown::MSG_COUNTDOWN_CANCEL {
                saw_cancel = true;
            }
        }
        assert!(saw_cancel);
        drop(ov);
        assert!(!IsWindow(Some(hwnd)).as_bool());
    });
}

#[test]
fn collapsed_mini_pill_preserves_timer_and_mic_state_and_expands_on_hover() {
    let dir = TempDir::new("otter-pill");
    let dir_path = dir.0.clone();
    let ui = hud::UiState::default();
    ui.monitor_bounds.set(Some(rect(0, 0, 1920, 1080)));
    let hud_state = hud::Hud {
        hint: Default::default(),
        launch: Box::new(move |_, fps, flags| {
            let dir_path = dir_path.clone();
            CaptureJob::spawn(move |cancel| {
                let s = Session::start(&dir_path, [64, 64], fps, 1000, 65536, 0, cancel)
                    .map_err(|e| e.to_string())?
                    .tick(0, || Ok([5, 6, 7, 255].repeat(64 * 64).into()))
                    .map_err(|e| e.to_string())?;
                while !flags.finish.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire) {
                    std::thread::park_timeout(Duration::from_millis(1));
                }
                s.finish(50).map_err(|e| e.to_string())
            })
        }),
        rect: rect(100, 100, 400, 300),
        window: None,
        work: rect(0, 0, 1920, 1080),
        flags: Default::default(),
        fps: Cell::new(30),
        last_status: Cell::new(None),
        closing: Cell::new(false),
        job: Default::default(),
        output: Default::default(),
        ui,
    };
    unsafe {
        let h = CreateDialogIndirectParamW(
            None,
            hud::template().as_ptr().cast(),
            None,
            Some(hud::proc),
            LPARAM(&hud_state as *const _ as isize),
        )
        .unwrap();
        let _win = Window(h);
        let click = |id| {
            SendMessageW(
                h,
                WM_COMMAND,
                Some(WPARAM(id as usize)),
                Some(LPARAM(GetDlgItem(Some(h), id).unwrap().0 as isize)),
            )
        };
        click(20);
        assert!(hud_state.flags.effective_audio_sources().microphone);
        let positions = || {
            [0, 23, 38, 40, 34, 35, 39, 36, 37, 32, 29, 12, 13, 2].map(|id| {
                let mut rc = RECT::default();
                GetWindowRect(
                    if id == 0 {
                        h
                    } else {
                        GetDlgItem(Some(h), id).unwrap()
                    },
                    &mut rc,
                )
                .unwrap();
                rc
            })
        };
        let enabled = |id| {
            windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                GetDlgItem(Some(h), id).unwrap(),
            )
            .as_bool()
        };
        let before = positions();
        assert!(!enabled(32) && !enabled(13) && enabled(40));
        click(38);
        click(40);
        assert!(hud_state.flags.follow_enabled.load(Ordering::Acquire));
        assert!(hud_state.flags.auto_zoom_enabled.load(Ordering::Acquire));
        crate::desktop::modal_bitmap_fixture::recording_pair(h, "record-hud-ready", true);
        click(12);
        assert_eq!(positions(), before);
        assert!(enabled(32) && enabled(13) && enabled(38) && !enabled(40));
        hud_state.flags.elapsed.store(14_000, Ordering::Release);
        crate::desktop::modal_bitmap_fixture::recording_pair(h, "record-hud-active", true);
        click(12);
        assert!(hud_state.flags.pause.load(Ordering::Acquire));
        crate::desktop::modal_bitmap_fixture::recording_pair(h, "record-hud-paused", true);
        assert!(hud_state.flags.pause.load(Ordering::Acquire));
        click(12);
        assert!(!hud_state.flags.pause.load(Ordering::Acquire));
        assert_eq!(positions(), before);
        // The legacy setup control is disabled during capture. The live pill
        // is the separately routed ID_AUDIO_MIC (35).
        click(35);
        assert!(hud_state.flags.live_mix.is_mic_muted());
        hud_state.ui.dock_edge.set(Some(DockEdge::Top));
        hud::collapse::set_capsule_collapsed(h, &hud_state, true);
        let mut rc = RECT::default();
        GetWindowRect(h, &mut rc).unwrap();
        assert_eq!(
            (rc.right - rc.left, rc.bottom - rc.top),
            (modal_shell::px(h, 124), modal_shell::px(h, 24))
        );
        crate::desktop::modal_bitmap_fixture::recording_pair(h, "record-hud-mini", true);
        assert_eq!(hud_state.flags.elapsed.load(Ordering::Acquire), 14_000);
        assert!(hud_state.flags.live_mix.is_mic_muted());
        SendMessageW(h, WM_MOUSEMOVE, None, Some(LPARAM(1 | (1 << 16))));
        let entered = hud_state.ui.hover_since.get().unwrap();
        for (elapsed, collapsed) in [(149, true), (150, false)] {
            let now = entered + Duration::from_millis(elapsed);
            hud::collapse::tick_collapse_at(h, &hud_state, now, || true);
            assert_eq!(hud_state.ui.collapsed.get(), collapsed);
        }
        GetWindowRect(h, &mut rc).unwrap();
        assert_eq!(
            (rc.right - rc.left, rc.bottom - rc.top),
            (modal_shell::px(h, hud::STRIP_W_DIP), modal_shell::px(h, 38))
        );
        assert_eq!(positions(), before);
        click(13);
        assert!(hud_state.flags.finish.load(Ordering::Acquire));
        drop(_win);
        assert!(!appearance::tracks(h));
    }
}
