//! Exercise Win32 capture and off-screen invalidation without starting the desktop host.
use super::*;
use windows::{
    core::w,
    Win32::Graphics::Gdi::{GetUpdateRect, ValidateRect},
};

struct Fixture {
    hwnd: HWND,
    input: Controller,
    schedules: Cell<u32>,
}
const TOP: RECT = RECT {
    left: 10,
    top: 10,
    right: 70,
    bottom: 60,
};
const BACK: RECT = RECT {
    left: 0,
    top: 0,
    right: 100,
    bottom: 100,
};
impl Fixture {
    fn new(mode: Mode) -> Self {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                -32000,
                -32000,
                100,
                100,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        Self {
            hwnd,
            input: Controller::new(100, 100, vec![TOP, BACK], mode),
            schedules: Cell::new(0),
        }
    }
    fn send(&self, message: u32, wp: usize, lp: isize) -> bool {
        unsafe {
            self.input
                .dispatch(self.hwnd, message, WPARAM(wp), LPARAM(lp), &|| {
                    self.schedules.set(self.schedules.get() + 1)
                })
        }
    }
    fn mouse(&self, message: u32, x: isize, y: isize) {
        assert!(self.send(message, 0, x | (y << 16)));
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[test]
fn quick_click_commits_front_window_and_ignores_late_input() {
    let f = Fixture::new(Mode::Quick);
    f.mouse(WM_LBUTTONDOWN, 20, 20);
    assert_eq!(unsafe { GetCapture() }, f.hwnd);
    f.mouse(WM_LBUTTONUP, 20, 20);
    assert_ne!(unsafe { GetCapture() }, f.hwnd);
    assert!(f.input.done());
    assert_eq!(f.input.result(), Some((TOP, false)));
    f.mouse(WM_LBUTTONDOWN, 90, 90);
    f.mouse(WM_LBUTTONUP, 90, 90);
    assert_eq!(f.input.result(), Some((TOP, false)));
    assert_ne!(unsafe { GetCapture() }, f.hwnd);
}

#[test]
fn hover_schedules_only_new_points_and_repaints_only_changed_windows() {
    let f = Fixture::new(Mode::Live);
    f.input.prime(|p| p.set(Some(POINT { x: 20, y: 20 })));
    assert_eq!(f.input.preview_rect(), Some(TOP));
    // A hidden HWND has no update region. Keep this fixture off-screen and unfocused.
    unsafe {
        let _ = ShowWindow(f.hwnd, SW_SHOWNOACTIVATE);
    }
    assert!(unsafe { ValidateRect(Some(f.hwnd), None).as_bool() });
    f.mouse(WM_MOUSEMOVE, 21, 20);
    f.mouse(WM_MOUSEMOVE, 21, 20);
    assert_eq!(f.schedules.get(), 1);
    assert!(!unsafe { GetUpdateRect(f.hwnd, None, false).as_bool() });
    f.mouse(WM_MOUSEMOVE, 70, 20);
    assert_eq!(f.schedules.get(), 2);
    assert!(unsafe { GetUpdateRect(f.hwnd, None, false).as_bool() });
    assert_eq!(f.input.preview_rect(), Some(BACK));
    f.mouse(WM_LBUTTONDBLCLK, 70, 20);
    assert_eq!(f.input.result(), Some((BACK, true)));
}

#[test]
fn adjust_waits_for_enter_and_leaves_copy_and_paint_to_host() {
    let f = Fixture::new(Mode::Adjust);
    f.mouse(WM_LBUTTONDOWN, 5, 5);
    f.mouse(WM_LBUTTONUP, 40, 30);
    assert!(!f.input.done());
    assert_eq!(f.input.result(), None);
    assert!(!f.send(WM_PAINT, 0, 0));
    assert!(!f.send(WM_KEYDOWN, 0x43, 0));
    assert!(!f.input.done());
    assert!(f.send(WM_KEYDOWN, VK_RETURN.0 as usize, 0));
    assert_eq!(
        f.input.result(),
        Some((
            RECT {
                left: 5,
                top: 5,
                right: 40,
                bottom: 30
            },
            false
        ))
    );
}
