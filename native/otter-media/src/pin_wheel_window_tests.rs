//! Private message-only windows exercise the real thread queue; no global input injection.
use super::*;
use windows::core::w;
struct Window(HWND);
impl Window {
    fn new() -> Self {
        unsafe {
            Self(
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    None,
                    WINDOW_STYLE::default(),
                    0,
                    0,
                    0,
                    0,
                    Some(HWND_MESSAGE),
                    None,
                    None,
                    None,
                )
                .unwrap(),
            )
        }
    }
    fn post(&self, msg: u32, wp: WPARAM, lp: LPARAM) {
        unsafe { PostMessageW(Some(self.0), msg, wp, lp).unwrap() }
    }
    fn take(&self) -> Option<(u32, WPARAM)> {
        let mut msg = MSG::default();
        unsafe {
            PeekMessageW(&mut msg, Some(self.0), 0, 0, PM_REMOVE)
                .as_bool()
                .then_some((msg.message, msg.wParam))
        }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
fn wheel(delta: i16, mods: usize) -> WPARAM {
    WPARAM(((delta as u16 as usize) << 16) | mods)
}
const ACK: u32 = WM_APP + 117;
const RECTANGLE: PinRect = PinRect {
    x: -300,
    y: -200,
    width: 400,
    height: 300,
};
#[test]
fn zoom_accepts_proxy_and_ack_but_stops_at_keyboard_or_modifier_change() {
    let host = Window::new();
    let proxy = Window::new();
    let queue = WheelQueue {
        hwnd: host.0,
        proxy: Some(proxy.0),
        owns: &|| true,
    };
    let wp = wheel(120, 8);
    let lp = LPARAM((-100i16 as u16 as isize) | ((-50i16 as u16 as isize) << 16));
    for (msg, key) in [(WM_KEYDOWN, WPARAM(65)), (WM_MOUSEWHEEL, wheel(120, 0))] {
        host.post(ACK, WPARAM(0), lp);
        proxy.post(WM_MOUSEWHEEL, wp, lp);
        host.post(msg, key, lp);
        host.post(WM_MOUSEWHEEL, wp, lp);
        let target = unsafe { queue.zoom(&mut WheelZoom::default(), RECTANGLE, wp, lp, ACK) };
        assert_eq!(
            target,
            Some(PinRect {
                x: -342,
                y: -232,
                width: 484,
                height: 363
            }),
            "barrier {msg}"
        );
        assert_eq!(proxy.take(), None);
        assert_eq!(host.take(), Some((msg, key)));
        assert_eq!(host.take(), Some((WM_MOUSEWHEEL, wp)));
    }
}
#[test]
fn opacity_clamps_each_packet_and_preserves_ack_and_remaining_wheel() {
    let host = Window::new();
    let queue = WheelQueue {
        hwnd: host.0,
        proxy: None,
        owns: &|| true,
    };
    let wp = wheel(120, 0);
    host.post(WM_MOUSEWHEEL, wp, LPARAM(0));
    host.post(ACK, WPARAM(0), LPARAM(0));
    host.post(WM_MOUSEWHEEL, wp, LPARAM(0));
    let burst = unsafe { queue.opacity(wheel(-120, 0)) }.unwrap();
    for (initial, lock, expected) in [(0.1, true, 0.17), (0.1, false, 0.12), (0.02, true, 0.14)] {
        assert!((burst.apply(initial, lock) - expected).abs() < 1e-6);
    }
    assert_eq!(host.take(), Some((ACK, WPARAM(0))));
    assert_eq!(host.take(), Some((WM_MOUSEWHEEL, wp)));
}
#[test]
fn invalid_owner_and_foreign_window_never_lose_a_packet() {
    let host = Window::new();
    let other = Window::new();
    let wp = wheel(120, 0);
    for owns in [true, false] {
        let queued = if owns { &other } else { &host };
        queued.post(WM_MOUSEWHEEL, wp, LPARAM(0));
        let queue = WheelQueue {
            hwnd: host.0,
            proxy: None,
            owns: &|| owns,
        };
        let result =
            unsafe { queue.zoom(&mut WheelZoom::default(), RECTANGLE, wp, LPARAM(0), ACK) };
        assert_eq!(result.is_some(), owns);
        assert_eq!(queued.take(), Some((WM_MOUSEWHEEL, wp)));
    }
}

#[test]
fn stale_owner_leaves_geometry_ack_queued_and_long_burst_yields() {
    let host = Window::new();
    let wp = wheel(1, 0);
    let queue = WheelQueue {
        hwnd: host.0,
        proxy: None,
        owns: &|| false,
    };
    host.post(ACK, WPARAM(0), LPARAM(0));
    assert_eq!(
        unsafe { queue.zoom(&mut WheelZoom::default(), RECTANGLE, wp, LPARAM(0), ACK) },
        None
    );
    assert!(unsafe { queue.opacity(wp) }.is_none());
    assert_eq!(host.take(), Some((ACK, WPARAM(0))));
    let queue = WheelQueue {
        hwnd: host.0,
        proxy: None,
        owns: &|| true,
    };
    for _ in 0..256 {
        host.post(WM_MOUSEWHEEL, wp, LPARAM(0));
    }
    let burst = unsafe { queue.opacity(wp) }.unwrap();
    assert!((burst.apply(0.0, false) - 0.256).abs() < 1e-5);
    assert_eq!(host.take(), Some((WM_MOUSEWHEEL, wp)));
    assert_eq!(host.take(), None);
}
