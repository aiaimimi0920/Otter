//! Hold the real encoder before it reads the synthetic snapshot. The fake
//! board is installed on the private UI thread before invoking the pin command.
use super::*;
use std::sync::mpsc::{channel, Receiver, Sender};

pub(in crate::desktop::copy_job) struct Gate {
    entered: Sender<()>,
    release: Receiver<()>,
}
impl Gate {
    pub(in crate::desktop::copy_job) fn wait(self) -> Result<(), String> {
        self.entered.send(()).map_err(|e| e.to_string())?;
        self.release
            .recv_timeout(Duration::from_secs(10))
            .map_err(|e| e.to_string())
    }
}
thread_local! {
    static NEXT: RefCell<Option<Gate>> = const { RefCell::new(None) };
}
pub(in crate::desktop::copy_job) fn take_encoder_gate() -> Option<Gate> {
    NEXT.take()
}
pub(in crate::desktop) fn hold_next() -> (Receiver<()>, Sender<()>) {
    let (entered, at_gate) = channel();
    let (release, wait) = channel();
    NEXT.with_borrow_mut(|slot| {
        assert!(slot
            .replace(Gate {
                entered,
                release: wait
            })
            .is_none());
    });
    (at_gate, release)
}
struct IsolatedBoard(PathBuf);
impl Drop for IsolatedBoard {
    fn drop(&mut self) {
        BOARD.with_borrow_mut(|slot| *slot = None);
        std::fs::remove_dir_all(crate::temp_root::fixture_directory(&self.0)).unwrap();
    }
}

#[test]
fn pin_receipt_follows_flat_publication_not_command_return_or_encoder_completion() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let _board = IsolatedBoard(board::initialize());
        let a = [203, 7, 41, 255];
        let state = State::new(
            Some(desktop::image::Image {
                width: 64,
                height: 64,
                pixels: a.repeat(4096).into(),
            }),
            true,
        )
        .unwrap();
        state.canvas.borrow_mut().software_renderer = true;
        let pin = desktop::document_window::DocumentWindow::create(
            desktop::workspace_window_fixture::register(),
            state,
            false,
        )
        .unwrap();
        let h = pin.window.0;
        let s = &*pin.state;
        let target = desktop::Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("private consumer"),
                WS_POPUP,
                0,
                0,
                80,
                80,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let receipt = || s.extension_notices.borrow().image_receipt_window();
        let editable = |seq| s.editable_clipboard.borrow_mut().matching(seq).is_some();
        let clock = Instant::now();
        assert!(receipt().is_none());
        start(h, s);
        finish_preparation(s);
        poll(h, s);
        expect_board(1, a, false);
        let first = receipt().expect("A was published");
        assert!(editable(101));

        *s.canvas.borrow_mut() = desktop::edit_properties::redaction_output_tests::fixture(true);
        s.canvas.borrow_mut().software_renderer = true;
        let (at_gate, release) = hold_next();
        start(h, s);
        at_gate.recv_timeout(Duration::from_secs(10)).unwrap();
        board::mark(clock, "B-command-returned-encoder-held", 101);
        assert!(
            !IsWindow(Some(first)).as_bool(),
            "old acknowledgement survived"
        );
        let _ = ShowWindow(target.0, SW_SHOWNOACTIVATE);
        let _ = SetFocus(Some(target.0));
        assert_eq!(GetFocus(), target.0);
        poll(h, s);
        expect_board(1, a, false);
        assert!(receipt().is_none());
        board::mark(clock, "immediate-consumer-A", 101);
        release.send(()).unwrap();
        finish_preparation(s);
        expect_board(1, a, false);
        assert!(receipt().is_none());
        BOARD.with_borrow_mut(|b| b.as_mut().unwrap().busy = true);
        poll(h, s);
        expect_board(1, a, false);
        assert!(receipt().is_none() && editable(101));
        board::mark(clock, "prepared-open-busy-A", 101);
        BOARD.with_borrow_mut(|b| b.as_mut().unwrap().busy = false);
        poll(h, s);
        expect_board(2, [31, 77, 95, 255], true);
        assert!(editable(102));
        let second = receipt().expect("B was published");
        assert_eq!(GetFocus(), target.0, "receipt stole focus");
        poll(h, s);
        assert_eq!(receipt(), Some(second));
        board::mark(clock, "post-receipt-consumer-B", 102);

        start(h, s);
        finish_preparation(s);
        BOARD.with_borrow_mut(|b| b.as_mut().unwrap().sequence += 1);
        poll(h, s);
        assert!(s.copy_job.borrow().is_none() && receipt().is_none());
        expect_board(2, [31, 77, 95, 255], true);
        board::mark(clock, "new-owner-rejected-no-receipt", 103);
    });
}

#[test]
fn pin_dblclick_copy_closes_only_after_confirmed_publication() {
    use otter_core::pin_interaction_policy::{PinDoubleClickAction, PinInteractionPolicy};
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        for outcome in ["sequence-changed", "locked-after-copy", "confirmed"] {
            let _board = IsolatedBoard(board::initialize());
            let color = [203, 7, 41, 255];
            let state = State::new(
                Some(desktop::image::Image {
                    width: 64,
                    height: 64,
                    pixels: color.repeat(4096).into(),
                }),
                true,
            )
            .unwrap();
            state.canvas.borrow_mut().software_renderer = true;
            state.pin_interaction.set(PinInteractionPolicy {
                double_click_action: PinDoubleClickAction::CopyAndClose,
                ..Default::default()
            });
            let pin = desktop::document_window::DocumentWindow::create(
                desktop::workspace_window_fixture::register(),
                state,
                false,
            )
            .unwrap();
            let h = pin.window.0;
            let s = &*pin.state;
            let (at_gate, release) = hold_next();
            SendMessageW(h, WM_LBUTTONDBLCLK, None, Some(LPARAM(8 | (8 << 16))));
            at_gate.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(IsWindow(Some(h)).as_bool(), "{outcome}");
            poll(h, s);
            assert!(IsWindow(Some(h)).as_bool(), "{outcome}");
            release.send(()).unwrap();
            finish_preparation(s);
            assert!(IsWindow(Some(h)).as_bool(), "{outcome}");
            if outcome == "sequence-changed" {
                BOARD.with_borrow_mut(|b| b.as_mut().unwrap().sequence += 1);
            } else {
                BOARD.with_borrow_mut(|b| b.as_mut().unwrap().busy = true);
                poll(h, s);
                assert!(IsWindow(Some(h)).as_bool(), "busy: {outcome}");
                BOARD.with_borrow_mut(|b| b.as_mut().unwrap().busy = false);
                s.pin_locked.set(outcome == "locked-after-copy");
            }
            poll(h, s);
            assert_eq!(
                IsWindow(Some(h)).as_bool(),
                outcome != "confirmed",
                "{outcome}"
            );
            if outcome != "sequence-changed" {
                expect_board(1, color, false);
            }
        }
    });
}
