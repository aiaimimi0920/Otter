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
struct Board {
    sequence: u32,
    root: PathBuf,
    busy: bool,
    writes: usize,
    attempts: usize,
    png: Vec<u8>,
    dib: Vec<u8>,
    files: Vec<PathBuf>,
}
thread_local! {static BOARD:RefCell<Option<Board>>=const {RefCell::new(None)};}
pub(super) unsafe fn start_private(h: HWND, s: &State) -> bool {
    let args = BOARD.with_borrow(|b| {
        b.as_ref().map(|b| {
            (
                b.sequence,
                file_plan::Plan {
                    root: b.root.clone(),
                    stem: "synthetic".into(),
                    policy: s.cache_policy.get(),
                },
            )
        })
    });
    let Some((sequence, plan)) = args else {
        return false;
    };
    start_guarded_at(h, s, Some(plan), Some(sequence), None);
    true
}
pub(super) unsafe fn poll_private(h: HWND, s: &State) -> bool {
    let Some(sequence) = BOARD.with_borrow(|b| b.as_ref().map(|b| b.sequence)) else {
        return false;
    };
    publication::poll(
        h,
        s,
        || sequence,
        |_, p, expected| {
            BOARD.with_borrow_mut(|slot| {
                let b = slot.as_mut().unwrap();
                b.attempts += 1;
                if b.busy {
                    return Ok(Attempt::Busy(windows::core::Error::from(E_ACCESSDENIED)));
                }
                if Some(b.sequence) != expected {
                    return Ok(Attempt::Finished(None));
                }
                (b.png, b.dib, b.files) =
                    desktop::clipboard::isolated_formats(&p.ready.payload, &p.paths)?;
                b.sequence += 1;
                b.writes += 1;
                Ok(Attempt::Finished(Some(b.sequence)))
            })
        },
    );
    true
}
fn expect_board(writes: usize, color: [u8; 4], mask: bool) {
    BOARD.with_borrow(|b| {
        let b = b.as_ref().unwrap();
        assert_eq!(b.writes, writes);
        let image = desktop::export::decode_png(b.png.clone());
        let pixel = |x: usize, y: usize| 4 * (y * image.width as usize + x);
        for (idx, expected) in [
            (pixel(2, 2), color),
            (pixel(16, 16), if mask { [64, 64, 64, 255] } else { color }),
        ] {
            assert_eq!(image.pixels[idx..idx + 4], expected);
            assert_eq!(b.dib[124 + idx..128 + idx], expected);
        }
        assert_eq!(b.files.len(), 1);
        assert_eq!(std::fs::read(&b.files[0]).unwrap(), b.png);
        assert!(desktop::paste_input::file::encode(&b.files).is_ok());
    });
}
unsafe fn finish_preparation(s: &State) {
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
        let root = crate::test_temp_root().join(format!(
            "copy-board-{}",
            windows::Win32::System::Com::CoCreateGuid()
                .unwrap()
                .to_u128()
        ));
        std::fs::create_dir(&root).unwrap();
        BOARD.with_borrow_mut(|slot| {
            *slot = Some(Board {
                sequence: 100,
                root: root.clone(),
                busy: false,
                writes: 0,
                attempts: 0,
                png: vec![],
                dib: vec![],
                files: vec![],
            })
        });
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
        copy();
        finish_preparation(&state);
        tick();
        expect_board(1, a, false);
        *state.canvas.borrow_mut() =
            desktop::edit_properties::redaction_output_tests::fixture(true);
        state.canvas.borrow_mut().software_renderer = true;
        copy();
        let _ = SetFocus(Some(other));
        assert_eq!(GetFocus(), other);
        finish_preparation(&state);
        BOARD.with_borrow_mut(|b| b.as_mut().unwrap().busy = true);
        tick();
        expect_board(1, a, false);
        assert!(state.copy_job.borrow().as_ref().unwrap().pending.is_some());
        assert!(state
            .editable_clipboard
            .borrow_mut()
            .matching(101)
            .is_some());
        BOARD.with_borrow_mut(|b| b.as_mut().unwrap().busy = false);
        tick();
        expect_board(2, [31, 77, 95, 255], true);
        assert!(state
            .editable_clipboard
            .borrow_mut()
            .matching(102)
            .is_some());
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
        DestroyWindow(other).unwrap();
        DestroyWindow(hwnd).unwrap();
        BOARD.with_borrow_mut(|b| *b = None);
        let root = crate::temp_root::fixture_directory(&root);
        std::fs::remove_dir_all(root).unwrap();
    });
}
