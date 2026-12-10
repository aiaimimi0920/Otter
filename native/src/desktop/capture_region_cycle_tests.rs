//! History-cycle selector integration and physical-to-client geometry regressions.
use super::*;
use crate::desktop::workspace_window_fixture::with_private_input_desktop;

struct RestoreKeys([u8; 256]);
impl Drop for RestoreKeys {
    fn drop(&mut self) {
        unsafe {
            let _ = SetKeyboardState(&self.0);
        }
    }
}

unsafe fn clear_keys() -> (RestoreKeys, [u8; 256]) {
    let mut saved = [0u8; 256];
    GetKeyboardState(&mut saved).unwrap();
    let keys = [0u8; 256];
    SetKeyboardState(&keys).unwrap();
    (RestoreKeys(saved), keys)
}

unsafe fn state(hwnd: HWND) -> &'static Selection {
    &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Selection)
}

fn as_arr(r: RECT) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}

#[test]
fn repeated_r_and_shift_r_cycle_recent_regions_and_update_badge() {
    with_private_input_desktop(|| unsafe {
        let (_restore, mut keys) = clear_keys();
        let monitors = crate::desktop::capture_monitors::snapshot().unwrap();
        let [l, t, r, b] = monitors[0];
        let screen = RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        };
        let (r1, r2, r3) = (
            [l + 10, t + 10, l + 50, t + 40],
            [l + 20, t + 20, l + 80, t + 70],
            [l + 30, t + 30, l + 110, t + 90],
        );
        let mut regions = RecentRegions::new();
        for rect in [r1, r2, r3] {
            regions.push(Last::new(rect, monitors.clone()).unwrap());
        }
        let (selected, _) = window::select_capture_with_preset(
            screen,
            vec![],
            vec![],
            regions,
            None,
            false,
            Purpose::Ordinary,
            None,
            |hwnd| {
                let s = state(hwnd);
                s.hud.install(hwnd).unwrap();
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(b'R' as usize)), None);
                assert_eq!(s.model.get().rect, local_rect(s.origin, r3));
                assert!(s.cycle.borrow().badge_text().unwrap().contains("1/3"));
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(b'R' as usize)), None);
                assert_eq!(s.model.get().rect, local_rect(s.origin, r2));
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(b'R' as usize)), None);
                assert_eq!(s.model.get().rect, local_rect(s.origin, r1));
                assert_eq!(s.cycle.borrow().badge, Some((3, 3)));
                keys[VK_SHIFT.0 as usize] = 0x80;
                SetKeyboardState(&keys).unwrap();
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(b'R' as usize)), None);
                assert_eq!(s.model.get().rect, local_rect(s.origin, r2));
                assert_eq!(s.cycle.borrow().badge, Some((2, 3)));
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_RETURN.0 as usize)), None);
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(as_arr(selected.screen), r2);
    });
}

#[test]
fn prefilled_recapture_opens_adjustable_and_hands_off_to_tab_boolean_mode() {
    with_private_input_desktop(|| unsafe {
        let (_restore, _) = clear_keys();
        let monitors = crate::desktop::capture_monitors::snapshot().unwrap();
        let [l, t, r, b] = monitors[0];
        let screen = RECT {
            left: l,
            top: t,
            right: r,
            bottom: b,
        };
        let rect = [l + 16, t + 24, l + 96, t + 84];
        let last = Last::new(rect, monitors).unwrap();
        let (selected, _) = window::select_capture_with_preset(
            screen,
            vec![],
            vec![],
            RecentRegions::from_single(Some(last.clone())),
            Some(last),
            false,
            Purpose::Ordinary,
            None,
            |hwnd| {
                let s = state(hwnd);
                assert!(s.adjusting.get());
                assert_eq!(s.model.get().rect, local_rect(s.origin, rect));
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_TAB.0 as usize)), None);
                assert!(s.boolean.borrow().active && !s.adjusting.get());
                assert_eq!(
                    s.boolean.borrow().region.evaluate(None).outer_bounds,
                    Some([16, 24, 96, 84])
                );
                SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(VK_RETURN.0 as usize)), None);
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(as_arr(selected.screen), rect);
    });
}

#[test]
fn history_projection_keeps_negative_screen_origin_and_rejects_overflow() {
    assert_eq!(
        local_rect(POINT { x: -250, y: -120 }, [-220, -119, -40, 100]).map(as_arr),
        Some([30, 1, 210, 220])
    );
    assert!(local_rect(POINT { x: i32::MIN, y: 0 }, [0, 0, 20, 20]).is_none());
}

#[test]
fn missing_monitor_prefill_does_not_open_an_unrelated_selection() {
    with_private_input_desktop(|| unsafe {
        let monitors = crate::desktop::capture_monitors::snapshot().unwrap();
        let [left, top, right, bottom] = monitors[0];
        let x = monitors.iter().map(|m| m[2]).max().unwrap() + 100;
        let last = Last::new([x, 0, x + 20, 20], vec![[x, 0, x + 50, 50]]).unwrap();
        let found = window::select_capture_with_preset(
            RECT {
                left,
                top,
                right,
                bottom,
            },
            vec![],
            vec![],
            RecentRegions::default(),
            Some(last),
            false,
            Purpose::Ordinary,
            None,
            |_| panic!("a disconnected region must not open the selector"),
        )
        .unwrap();
        assert!(found.is_none());
    });
}
