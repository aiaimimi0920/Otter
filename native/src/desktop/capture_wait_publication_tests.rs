//! A private-desktop modal and real hard link exercise the publication receipt
//! across CaptureJob cancellation and the wait dialog's terminal-error path.
use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

thread_local! {
    static MODAL: RefCell<Option<mpsc::Sender<isize>>> = const { RefCell::new(None) };
}
unsafe extern "system" fn observe_modal(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lp.0 != 0 {
        let message = &*(lp.0 as *const CWPSTRUCT);
        if message.message == WM_INITDIALOG {
            if let Some(sender) = MODAL.with_borrow_mut(Option::take) {
                let _ = sender.send(message.hwnd.0 as isize);
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}
struct Fixture {
    root: PathBuf,
    hook: Option<ShowProbe>,
}
impl Fixture {
    unsafe fn new(sender: mpsc::Sender<isize>) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "wait-publication-{:?}",
            windows::Win32::System::Com::CoCreateGuid().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        assert_eq!(
            root.canonicalize().unwrap().parent(),
            Some(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .canonicalize()
                    .unwrap()
                    .as_path()
            )
        );
        MODAL.set(Some(sender));
        Self {
            root,
            hook: Some(ShowProbe(
                SetWindowsHookExW(
                    WH_CALLWNDPROC,
                    Some(observe_modal),
                    None,
                    windows::Win32::System::Threading::GetCurrentThreadId(),
                )
                .unwrap(),
            )),
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.hook.take();
        MODAL.set(None);
        for name in ["stage.tmp", "Recording.gif"] {
            let path = self.root.join(name);
            if path.exists() {
                fs::remove_file(path).unwrap();
            }
        }
        fs::remove_dir(&self.root).unwrap();
    }
}

#[test]
fn committed_video_receipt_wins_over_cancel_and_display_change_but_precommit_cancel_does_not() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        for (committed, message) in [
            (true, WM_CLOSE),
            (true, WM_DISPLAYCHANGE),
            (false, WM_CLOSE),
        ] {
            let (send, receive) = mpsc::channel();
            let fixture = Fixture::new(send);
            let source = fixture.root.join("stage.tmp");
            let output = fixture.root.join("Recording.gif");
            fs::write(&source, b"completed recording").unwrap();
            let saved = output.clone();
            let result = publish_video_near(HWND::default(), None, move |cancel| {
                let hwnd = HWND(receive.recv_timeout(Duration::from_secs(5)).unwrap() as *mut _);
                if committed {
                    fs::hard_link(&source, &saved).unwrap();
                }
                PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0)).unwrap();
                let deadline = Instant::now() + Duration::from_secs(5);
                while !cancel.load(Ordering::Acquire) {
                    assert!(
                        Instant::now() < deadline,
                        "modal did not deliver cancellation"
                    );
                    std::thread::yield_now();
                }
                if committed {
                    Ok(saved)
                } else {
                    Err("Publication cancelled before commit".into())
                }
            })
            .unwrap();
            assert_eq!(result, committed.then(|| output.clone()));
            assert_eq!(output.exists(), committed);
            if committed {
                assert_eq!(fs::read(output).unwrap(), b"completed recording");
            }
        }
    });
}
