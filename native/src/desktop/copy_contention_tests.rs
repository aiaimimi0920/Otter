//! Only this private desktop thread substitutes the external clipboard. The
//! owner WndProc, worker, file staging, timers, copy authority and receipt are real.
use super::*;
use crate::desktop::{self, clipboard::Attempt};
use std::{
    cell::RefCell,
    path::PathBuf,
    time::{Duration, Instant},
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
#[path = "copy_isolated_board.rs"]
mod board;
#[path = "copy_receipt_timing_tests.rs"]
pub(super) mod receipt_tests;
pub(in crate::desktop) use board::{expect_animation_formats, isolated_board_guard};
use board::{expect_board, BOARD};
pub(super) use board::{poll_private, start_private};
pub(in crate::desktop) use receipt_tests::hold_next;
pub(in crate::desktop) unsafe fn finish_preparation(s: &State) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !s
        .copy_job
        .borrow()
        .as_ref()
        .expect("copy was not routed")
        .ready_to_join
        .load(Ordering::Acquire)
    {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
}
#[test]
fn pin_copy_normal_focus_switch_busy_and_latest_request_keep_exact_flat_formats() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let root = board::initialize();
        let a = [203, 7, 41, 255];
        let state = Box::new(
            State::new(
                Some(desktop::image::Image {
                    width: 64,
                    height: 64,
                    pixels: a.repeat(4096).into(),
                }),
                true,
            )
            .unwrap(),
        );
        state.canvas.borrow_mut().software_renderer = true;
        let instance = desktop::workspace_window_fixture::register();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("Otter.Native.Workspace"),
            w!("private pin"),
            WS_POPUP,
            0,
            0,
            80,
            80,
            None,
            None,
            Some(instance),
            Some((&*state as *const State).cast()),
        )
        .unwrap();
        let other = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("private target"),
            WS_POPUP,
            100,
            0,
            80,
            80,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(other, SW_SHOWNOACTIVATE);
        let _ = SetFocus(Some(hwnd));
        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(LPARAM(0x20002)));
        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(LPARAM(0x20002)));
        let copy = || {
            let mut keys = [0; 256];
            keys[VK_CONTROL.0 as usize] = 0x80;
            SetKeyboardState(&keys).unwrap();
            let focused = GetFocus();
            assert_eq!(focused, hwnd, "copy must route to the clicked pin");
            SendMessageW(focused, WM_KEYDOWN, Some(WPARAM(0x43)), Some(LPARAM(1)));
            SetKeyboardState(&[0; 256]).unwrap();
        };
        let tick = || {
            SendMessageW(hwnd, WM_TIMER, Some(WPARAM(TIMER)), None);
        };
        let start = Instant::now();
        let mark = |event, seq| board::mark(start, event, seq);
        copy();
        finish_preparation(&state);
        tick();
        expect_board(1, a, false);
        *state.canvas.borrow_mut() =
            desktop::edit_properties::redaction_output_tests::fixture(true);
        state.canvas.borrow_mut().software_renderer = true;
        copy();
        mark("B-enqueued", 101);
        let _ = SetFocus(Some(other));
        assert_eq!(GetFocus(), other);
        expect_board(1, a, false);
        mark("immediate-paste-A", 101);
        finish_preparation(&state);
        mark("B-prepared", 101);
        BOARD.with_borrow_mut(|b| b.as_mut().unwrap().busy = true);
        tick();
        expect_board(1, a, false);
        mark("busy-no-write", 101);
        assert!(state.copy_job.borrow().as_ref().unwrap().pending.is_some());
        let editable = |seq| {
            state
                .editable_clipboard
                .borrow_mut()
                .matching(seq)
                .is_some()
        };
        assert!(editable(101));
        BOARD.with_borrow_mut(|b| b.as_mut().unwrap().busy = false);
        tick();
        mark("B-published", 102);
        expect_board(2, [31, 77, 95, 255], true);
        mark("post-publication-paste-B", 102);
        assert!(editable(102));
        // A queued copy must not defeat a newer document or external sequence.
        let _ = SetFocus(Some(hwnd));
        copy();
        finish_preparation(&state);
        BOARD.with_borrow_mut(|b| b.as_mut().unwrap().busy = true);
        tick();
        *state.canvas.borrow_mut() = Canvas::new(Some(desktop::image::Image {
            width: 64,
            height: 64,
            pixels: a.repeat(4096).into(),
        }))
        .unwrap();
        copy();
        tick();
        finish_preparation(&state);
        BOARD.with_borrow_mut(|b| b.as_mut().unwrap().busy = false);
        tick();
        expect_board(3, a, false);
        copy();
        finish_preparation(&state);
        BOARD.with_borrow_mut(|b| b.as_mut().unwrap().busy = true);
        tick();
        BOARD.with_borrow_mut(|b| b.as_mut().unwrap().sequence += 1);
        tick();
        expect_board(3, a, false);
        assert!(state.copy_job.borrow().is_none());
        mark("external-sequence-rejected", 104);
        DestroyWindow(other).unwrap();
        DestroyWindow(hwnd).unwrap();
        BOARD.with_borrow_mut(|b| *b = None);
        let root = crate::temp_root::fixture_directory(&root);
        std::fs::remove_dir_all(root).unwrap();
    });
}
