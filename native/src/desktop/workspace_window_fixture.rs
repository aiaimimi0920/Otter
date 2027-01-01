//! The test process centrally owns the document class; individual cases still release their own HWNDs.
pub(crate) use otter_desktop_kit::private_desktop::{
    private_input_thread, with_private_desktop, with_private_input_desktop,
};
use std::{
    cell::{Cell, RefCell},
    sync::Once,
};
use windows::core::{w, Error};
use windows::Win32::Foundation::{HINSTANCE, HWND};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{RegisterClassW, CS_DBLCLKS, WNDCLASSW};

pub(super) unsafe fn register() -> HINSTANCE {
    static REGISTER: Once = Once::new();
    let instance = HINSTANCE::from(GetModuleHandleW(None).unwrap());
    REGISTER.call_once(|| {
        let atom = RegisterClassW(&WNDCLASSW {
            style: CS_DBLCLKS,
            hInstance: instance,
            lpszClassName: w!("Otter.Native.Workspace"),
            // Preserve actual window-procedure identity so endpoint exclusion distinguishes ordinary documents from Live.
            lpfnWndProc: Some(super::procedure::window_proc),
            ..Default::default()
        });
        assert!(
            atom != 0,
            "register workspace test class: {}",
            Error::from_win32()
        );
    });
    instance
}

thread_local! {
    static CREATE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    static CANDIDATE: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
}

// Inject one reentrancy only when explicitly arranged by the test thread; other messages retain production WndProc.
pub(super) fn during_create(action: impl FnOnce() + 'static) {
    CREATE.with(|slot| {
        assert!(slot.borrow().is_none());
        *slot.borrow_mut() = Some(Box::new(action));
    });
}

pub(super) fn take_candidate() -> HWND {
    let hwnd = CANDIDATE.with(|slot| slot.replace(HWND::default()));
    assert!(!hwnd.0.is_null(), "WM_NCCREATE hook did not run");
    hwnd
}

pub(super) fn on_create(hwnd: HWND) {
    let action = CREATE.with(|slot| slot.borrow_mut().take());
    if let Some(action) = action {
        CANDIDATE.with(|slot| slot.set(hwnd));
        action();
    }
}
