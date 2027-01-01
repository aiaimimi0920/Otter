//! Isolated Win32 test desktops so UI focus and hit-test fixtures never disturb the user's desktop.
use std::cell::Cell;
use windows::Win32::System::{StationsAndDesktops::*, Threading::GetCurrentThreadId};

thread_local! {
    static PRIVATE_INPUT: Cell<bool> = const { Cell::new(false) };
}

struct PrivateDesktop(HDESK);

// SAFETY: HDESK is a process-wide handle; assignment affects only the calling
// thread. The worker only borrows it and the owner closes it after joining.
unsafe impl Sync for PrivateDesktop {}

impl PrivateDesktop {
    fn create() -> Self {
        let thread = unsafe { GetCurrentThreadId() };
        let name = windows::core::HSTRING::from(format!(
            "Otter.Workspace.HitTest.{}.{thread}",
            std::process::id(),
        ));
        Self(unsafe {
            CreateDesktopW(
                &name,
                None,
                None,
                DESKTOP_CONTROL_FLAGS(0),
                DESKTOP_CREATEWINDOW.0
                    | DESKTOP_CREATEMENU.0
                    | DESKTOP_HOOKCONTROL.0
                    | DESKTOP_READOBJECTS.0
                    | DESKTOP_WRITEOBJECTS.0,
                None,
            )
            .expect("create isolated workspace test desktop")
        })
    }

    fn assign(&self) {
        unsafe { SetThreadDesktop(self.0) }.expect("assign isolated workspace test desktop");
    }

    fn close(&mut self) -> windows::core::Result<()> {
        if !self.0.is_invalid() {
            unsafe { CloseDesktop(self.0)? };
            self.0 = HDESK::default();
        }
        Ok(())
    }
}

impl Drop for PrivateDesktop {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// Isolates native hit tests from unrelated topmost windows without switching the input desktop.
pub fn with_private_desktop(test: impl FnOnce()) {
    struct RestoreDesktop(Option<HDESK>);
    impl RestoreDesktop {
        fn restore(&mut self) -> windows::core::Result<()> {
            if let Some(previous) = self.0.take() {
                unsafe { SetThreadDesktop(previous)? };
            }
            Ok(())
        }
    }
    impl Drop for RestoreDesktop {
        fn drop(&mut self) {
            let _ = self.restore();
        }
    }

    let previous = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.unwrap();
    let mut desktop = PrivateDesktop::create();
    desktop.assign();
    // On unwind the restore guard runs before the owned desktop is dropped.
    let mut restore = RestoreDesktop(Some(previous));
    test();
    restore
        .restore()
        .expect("restore workspace test thread desktop");
    desktop
        .close()
        .expect("close isolated workspace test desktop");
}

/// Keep thread-focus tests off the user's input desktop. A fresh thread owns
/// its IME setting and all HWNDs. Close the desktop after that thread exits.
pub fn with_private_input_desktop(test: impl FnOnce() + Send + 'static) {
    #[link(name = "imm32")]
    unsafe extern "system" {
        fn ImmDisableIME(thread: u32) -> i32;
    }
    let mut desktop = PrivateDesktop::create();
    let outcome = std::thread::scope(|scope| {
        let assigned = &desktop;
        scope
            .spawn(move || {
                assigned.assign();
                assert_ne!(unsafe { ImmDisableIME(GetCurrentThreadId()) }, 0);
                PRIVATE_INPUT.with(|active| active.set(true));
                test();
                PRIVATE_INPUT.with(|active| active.set(false));
            })
            .join()
    });
    // Switching a live worker back to its original desktop was not enough:
    // CloseDesktop could still report ERROR_BUSY. Close only after join.
    let closed = desktop.close();
    if let Err(panic) = outcome {
        if let Err(error) = closed {
            eprintln!("close isolated workspace input desktop after panic: {error}");
        }
        std::panic::resume_unwind(panic);
    }
    closed.expect("close isolated workspace input desktop after thread exit");
}

pub fn private_input_thread() -> bool {
    PRIVATE_INPUT.with(Cell::get)
}
