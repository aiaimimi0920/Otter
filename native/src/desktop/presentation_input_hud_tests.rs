//! Only hidden dialogs and explicit local button messages. The synthetic
//! worker never opens a source; tests inject its accepted-frame receipt.
use super::*;
#[path = "record_hint_badge_tests.rs"]
mod badge_frames;
fn state() -> Hud {
    Hud {
        hint: Default::default(),
        launch: Box::new(|_, _, flags| {
            let (ready, started) = std::sync::mpsc::channel();
            let job = CaptureJob::spawn(move |cancel| {
                let _guard = flags.proof.guard();
                ready.send(()).unwrap();
                while !flags.finish.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire) {
                    std::thread::park_timeout(Duration::from_millis(1));
                }
                Err("synthetic exit".into())
            })?;
            started.recv_timeout(Duration::from_secs(3)).unwrap();
            Ok(job)
        }),
        window: None,
        rect: RECT {
            left: 0,
            top: 0,
            right: 64,
            bottom: 64,
        },
        work: RECT {
            left: -2000,
            top: -2000,
            right: 2000,
            bottom: 2000,
        },
        flags: Default::default(),
        fps: Cell::new(30),
        last_status: Cell::new(None),
        closing: Cell::new(false),
        job: Default::default(),
        output: Default::default(),
        ui: Default::default(),
    }
}
#[test]
fn local_recording_permission_is_an_independent_revocable_session_choice() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let s = state();
        let win = dialog(&s);
        let h = win.0;
        let checked = |id| SendDlgItemMessageW(h, id, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 != 0;
        click(h, 18);
        assert!(!checked(18)); // no recording
        click(h, 15);
        click(h, 12);
        assert!(checked(15) && !checked(18));
        click(h, 15);
        click(h, 18);
        assert!(checked(18) && !checked(15));
        click(h, 18);
        assert!(!checked(18));
        click(h, 18);
        click(h, 12); // pause revokes; resume cannot restore it
        click(h, 12);
        assert!(!checked(18));
        click(h, 18);
        assert!(checked(18));
        click(h, 13);
        assert!(!checked(18));
        assert!(s.flags.burn.grant(&s.flags.burn.target).is_none());
    });
}
unsafe fn dialog(s: &Hud) -> crate::desktop::Window {
    let h = CreateDialogIndirectParamW(
        None,
        template().as_ptr().cast(),
        None,
        Some(proc),
        LPARAM(s as *const _ as isize),
    )
    .unwrap();
    assert!(!IsWindowVisible(h).as_bool());
    crate::desktop::Window(h)
}
unsafe fn click(h: HWND, id: i32) {
    SendMessageW(
        h,
        WM_COMMAND,
        Some(WPARAM(id as usize)),
        Some(LPARAM(GetDlgItem(Some(h), id).unwrap().0 as isize)),
    );
}
unsafe fn text(h: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = GetDlgItemTextW(h, 16, &mut buf);
    String::from_utf16(&buf[..n as usize]).unwrap()
}
unsafe fn tick(h: HWND) {
    SendMessageW(h, WM_TIMER, Some(WPARAM(TIMER)), None);
}
#[test]
fn only_committed_own_commands_with_a_current_frame_can_pulse() {
    unsafe {
        let s = state();
        let win = dialog(&s);
        let h = win.0;
        let p = &s.flags.proof;
        click(h, 12);
        assert!(s.job.borrow().is_some());
        assert_eq!(p.ticket(), 0);
        tick(h);
        assert!(text(h).is_empty());
        click(h, 15); // no replay of the earlier Start
        let other = state();
        let other_win = dialog(&other);
        SendMessageW(
            h,
            WM_COMMAND,
            Some(WPARAM(12)),
            Some(LPARAM(
                GetDlgItem(Some(other_win.0), 12).unwrap().0 as isize,
            )),
        );
        assert!(!s.flags.pause.load(Ordering::Acquire));
        let own = GetDlgItem(Some(h), 12).unwrap();
        for id in [0x4142usize, 0x1000c, hints::RESUMED] {
            let source = if id == hints::RESUMED {
                LPARAM(0)
            } else {
                LPARAM(own.0 as isize)
            };
            SendMessageW(h, WM_COMMAND, Some(WPARAM(id)), Some(source));
        }
        s.hint.executed(h, p, 0xf00d).unwrap();
        assert_eq!(p.ticket(), 0);
        assert!(!s.flags.pause.load(Ordering::Acquire));
        click(h, 12); // pause
        click(h, 12); // resume
        let stale = p.ticket();
        assert_ne!(stale, 0);
        tick(h);
        assert!(text(h).is_empty());
        click(h, 12);
        click(h, 12);
        p.admitted(stale);
        tick(h);
        assert!(text(h).is_empty());
        SetWindowTextW(own, w!("synthetic private caption")).unwrap();
        p.admitted(p.ticket());
        tick(h);
        assert_eq!(text(h), ui_text::text("record-hint-resumed"));
        click(h, 12);
        assert!(text(h).is_empty() && p.ticket() == 0);
        click(h, 2);
    }
}
#[test]
fn stop_cancel_suspend_loss_of_proof_and_exit_clear_local_feedback() {
    unsafe {
        for edge in [
            "stop",
            "cancel",
            "suspend",
            "deactivate",
            "protection",
            "exit",
            "opt-out",
        ] {
            let s = state();
            let win = dialog(&s);
            let h = win.0;
            let p = &s.flags.proof;
            click(h, 15);
            click(h, 12);
            assert_ne!(p.ticket(), 0);
            p.admitted(p.ticket());
            tick(h);
            assert_eq!(text(h), ui_text::text("record-hint-started"), "{edge}");
            match edge {
                "stop" => click(h, 13),
                "cancel" => click(h, 2),
                "suspend" => {
                    SendMessageW(
                        h,
                        WM_POWERBROADCAST,
                        Some(WPARAM(PBT_APMSUSPEND as usize)),
                        None,
                    );
                }
                "deactivate" => {
                    SendMessageW(h, WM_ACTIVATEAPP, None, None);
                }
                "protection" => assert!(s
                    .hint
                    .require_proof(h, p, Err(Error::from(E_ACCESSDENIED)))
                    .is_err()),
                "exit" => {
                    use std::os::windows::io::AsRawHandle;
                    use windows::Win32::System::Threading::WaitForSingleObject;
                    let job = s.job.borrow();
                    let worker = job.as_ref().unwrap();
                    worker.cancel();
                    assert_eq!(
                        WaitForSingleObject(
                            HANDLE(worker.completion_handle().unwrap().as_raw_handle()),
                            5000
                        ),
                        WAIT_OBJECT_0
                    );
                    let mut msg = MSG::default();
                    assert!(
                        PeekMessageW(&mut msg, Some(h), hints::ENDED, hints::ENDED, PM_REMOVE)
                            .as_bool()
                    );
                    DispatchMessageW(&msg);
                }
                _ => click(h, 15),
            }
            assert!(text(h).is_empty() && p.ticket() == 0, "{edge}");
            assert!(s.hint.symbol(h, p, Instant::now()).is_none(), "{edge}");
            assert_eq!(
                SendDlgItemMessageW(h, 15, BM_GETCHECK, WPARAM(0), LPARAM(0)).0,
                0
            );
            click(h, 2);
        }
    }
}
