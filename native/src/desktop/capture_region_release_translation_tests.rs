//! Exercise the live selection HWND before mouse release, not just modifier decoding.
use super::*;
#[test]
fn capture_region_release_ctrl_shift_t_keeps_ctrl_t_distinct() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let mut keys = [0u8; 256];
        SetKeyboardState(&keys).unwrap();
        for (shift, action) in [(0, Intent::SilentOcr), (0x80, Intent::PinAndTranslate)] {
            let result = select_intent(screen(), vec![], None, false, |hwnd| {
                SendMessageW(hwnd, WM_LBUTTONDOWN, None, at(30, 25));
                SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(130, 75));
                keys[VK_CONTROL.0 as usize] = 0x80;
                keys[VK_SHIFT.0 as usize] = shift;
                SetKeyboardState(&keys).unwrap();
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(0x54)), None);
                keys.fill(0);
                SetKeyboardState(&keys).unwrap();
                if !state(hwnd).done.get() {
                    cancel(hwnd);
                }
            })
            .unwrap()
            .unwrap();
            assert_eq!(result.1, action);
            assert_eq!(result.0.right - result.0.left, 100);
        }
    });
}
