//! Send local pointer messages to owned HWNDs without moving the cursor or injecting global input.
use super::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
unsafe fn enter(hwnd: HWND) {
    SendMessageW(hwnd, WM_MOUSEMOVE, None, Some(LPARAM(5 | (5 << 16))));
}
unsafe fn background(hwnd: HWND, name: &str, color: [u8; 3]) {
    let pixels = pixels(hwnd, name);
    let count = pixels.iter().filter(|p| **p == color).count();
    assert!(
        count > pixels.len() / 2,
        "background mismatch {color:?}: {count}/{}",
        pixels.len()
    );
}
#[test]
fn surface_select_hover_enter_leave_and_disabled_cleanup_preserve_value() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let (window, _, hwnd) = mounted();
    window.show().unwrap();
    unsafe {
        enter(hwnd);
        let c = Graphite::Dark.colors();
        background(hwnd, "select-hover.png", bgr(c.hot));
        SendMessageW(hwnd, WM_MOUSELEAVE, None, None);
        background(hwnd, "select-leave.png", bgr(c.control));
        enter(hwnd);
        window.set_input_policy(false, false).unwrap();
        enter(hwnd);
        background(hwnd, "select-hover-disabled.png", bgr(c.control));
        window.set_input_policy(true, true).unwrap();
        background(hwnd, "select-hover-reenabled.png", bgr(c.control));
        assert_eq!(index(hwnd), 0);
    }
    assert!(!window.has_pending_edit());
    assert!(window.take_error().is_none());
}

#[test]
fn surface_select_hover_cancel_hide_and_outside_coordinates_clear_highlight() {
    let _com = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let (window, _, hwnd) = mounted();
    window.show().unwrap();
    unsafe {
        enter(hwnd);
        SendMessageW(hwnd, WM_CANCELMODE, None, None);
        let normal = bgr(Graphite::Dark.colors().control);
        background(hwnd, "select-hover-cancel.png", normal);
        enter(hwnd);
        let _ = ShowWindow(hwnd, SW_HIDE);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        background(hwnd, "select-hover-reshown.png", normal);
        enter(hwnd);
        // Capture may deliver coordinates outside the client area; decode the low 16 bits as signed.
        SendMessageW(hwnd, WM_MOUSEMOVE, None, Some(LPARAM(0xffff | (5 << 16))));
        background(hwnd, "select-hover-outside.png", normal);
        assert_eq!(index(hwnd), 0);
    }
    assert!(!window.has_pending_edit());
    assert!(window.take_error().is_none());
}
