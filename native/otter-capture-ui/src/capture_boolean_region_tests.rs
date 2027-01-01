//! Private-desktop end-to-end tests for Tab precision, smart Alt boolean operations, and pin hit pass-through.
use super::*;
use crate::capture_boolean_mask_delivery::{apply_mask_to_outcome, effective_mode};
use crate::workspace_window_fixture::with_private_input_desktop;
use otter_core::capture_boolean_region::{BooleanOp, BooleanRegion, GapFill, Step};

pub(super) struct RestoreKeys([u8; 256]);
impl Drop for RestoreKeys {
    fn drop(&mut self) {
        unsafe {
            let _ = SetKeyboardState(&self.0);
        }
    }
}

pub(super) unsafe fn keyboard_guard() -> (RestoreKeys, [u8; 256]) {
    let mut orig = [0u8; 256];
    GetKeyboardState(&mut orig).unwrap();
    (RestoreKeys(orig), [0u8; 256])
}

pub(super) fn at(x: isize, y: isize) -> Option<LPARAM> {
    Some(LPARAM(x | (y << 16)))
}

unsafe fn drag(hwnd: HWND, p0: (isize, isize), p1: (isize, isize)) {
    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), at(p0.0, p0.1));
    SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(p1.0, p1.1));
    SendMessageW(hwnd, WM_LBUTTONUP, None, at(p1.0, p1.1));
}
pub(super) unsafe fn key(hwnd: HWND, vk: u16) {
    SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(vk as usize)), Some(LPARAM(0)));
}
pub(super) unsafe fn state(hwnd: HWND) -> &'static Selection {
    &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Selection)
}

#[test]
fn mid_drag_tab_enters_boolean_mode_resizes_with_locked_hole_adds_island_and_commits() {
    with_private_input_desktop(|| unsafe {
        let (_restore, mut keys) = keyboard_guard();
        SetKeyboardState(&keys).unwrap();
        let area = RECT {
            left: -400,
            top: -200,
            right: 0,
            bottom: 100,
        };
        let (selected, whole) = window::select_capture_with_targets(
            area,
            vec![],
            vec![],
            None,
            false,
            Purpose::Ordinary,
            |hwnd| {
                let s = state(hwnd);
                assert!(s.dim.get().is_invalid(), "fast path must not create dim");
                s.hud.install(hwnd).unwrap();
                let hud = s.hud.get().unwrap();
                hud.use_boolean_tab();
                let format = hud.format();
                keys[VK_SHIFT.0 as usize] = 0x80;
                SetKeyboardState(&keys).unwrap();
                key(hwnd, VK_TAB.0);
                SendMessageW(
                    hwnd,
                    WM_KEYDOWN,
                    Some(WPARAM(VK_TAB.0 as usize)),
                    Some(LPARAM(1 << 30)),
                );
                assert_eq!(hud.format(), format.next());
                assert!(!s.boolean.borrow().active && !s.done.get());
                keys[VK_SHIFT.0 as usize] = 0;
                SetKeyboardState(&keys).unwrap();
                SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), at(20, 20));
                SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(100, 100));
                key(hwnd, VK_TAB.0);
                SendMessageW(
                    hwnd,
                    WM_KEYDOWN,
                    Some(WPARAM(VK_TAB.0 as usize)),
                    Some(LPARAM(1 << 30)),
                );
                assert_eq!(hud.format(), format.next());
                assert!(s.boolean.borrow().active && !s.done.get());
                keys[VK_SHIFT.0 as usize] = 0x80;
                SetKeyboardState(&keys).unwrap();
                key(hwnd, VK_TAB.0);
                assert_eq!(hud.format(), format.next().next());
                keys[VK_SHIFT.0 as usize] = 0;
                SetKeyboardState(&keys).unwrap();
                SendMessageW(hwnd, WM_LBUTTONUP, None, at(100, 100));
                assert!(
                    !s.done.get(),
                    "Tab mid-drag release must stay in boolean mode"
                );
                assert_eq!(
                    s.boolean.borrow().region.evaluate(None).outer_bounds,
                    Some([20, 20, 100, 100])
                );
                let dim = s.dim.get();
                let rgn = CreateRectRgn(0, 0, 0, 0);
                let read = GetWindowRgn(dim, rgn);
                let probes = [(5, 5), (21, 21)].map(|(x, y)| PtInRegion(rgn, x, y).as_bool());
                let _ = DeleteObject(rgn.into());
                assert_ne!(read, RGN_ERROR);
                assert_eq!(probes, [true, false], "dim HRGN uses client coordinates");

                // Alt + drag inside cuts out a privacy hole.
                keys[VK_MENU.0 as usize] = 0x80;
                SetKeyboardState(&keys).unwrap();
                SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), at(40, 40));
                SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), at(60, 60));
                SendMessageW(hwnd, WM_LBUTTONUP, None, at(60, 40));
                assert_eq!(
                    s.boolean.borrow().region.steps().len(),
                    1,
                    "a zero-height release must not commit the stale previous preview"
                );
                drag(hwnd, (40, 40), (60, 60));
                assert!(!s.boolean.borrow().region.evaluate(None).contains(50, 50));

                // Release Alt and widen right outer edge +40 px; hole stays locked in place.
                keys[VK_MENU.0 as usize] = 0;
                SetKeyboardState(&keys).unwrap();
                drag(hwnd, (100, 60), (140, 60));
                let after_resize = s.boolean.borrow().region.evaluate(None);
                assert_eq!(after_resize.outer_bounds, Some([20, 20, 140, 100]));
                assert!(!after_resize.contains(50, 50));
                assert!(after_resize.contains(130, 60));
                let rgn = CreateRectRgn(0, 0, 0, 0);
                let read = GetWindowRgn(dim, rgn);
                let probes = [(50, 50), (130, 60)].map(|(x, y)| PtInRegion(rgn, x, y).as_bool());
                let _ = DeleteObject(rgn.into());
                assert_ne!(read, RGN_ERROR);
                assert_eq!(probes, [true, false]);

                // Alt + drag outside adds a disconnected second island.
                keys[VK_MENU.0 as usize] = 0x80;
                SetKeyboardState(&keys).unwrap();
                drag(hwnd, (160, 20), (200, 60));
                assert_eq!(
                    s.boolean.borrow().region.evaluate(None).outer_bounds,
                    Some([20, 20, 200, 100])
                );

                // Ctrl+Z undoes second island, then re-add, cycle G gap fill, and Enter to commit.
                keys[VK_MENU.0 as usize] = 0;
                keys[VK_CONTROL.0 as usize] = 0x80;
                SetKeyboardState(&keys).unwrap();
                key(hwnd, 0x5A);
                assert_eq!(
                    s.boolean.borrow().region.evaluate(None).outer_bounds,
                    Some([20, 20, 140, 100])
                );
                keys[VK_CONTROL.0 as usize] = 0;
                keys[VK_MENU.0 as usize] = 0x80;
                SetKeyboardState(&keys).unwrap();
                drag(hwnd, (160, 20), (200, 60));
                keys[VK_MENU.0 as usize] = 0;
                SetKeyboardState(&keys).unwrap();
                key(hwnd, 0x47);
                assert_eq!(s.boolean.borrow().gap, GapFill::White);
                key(hwnd, 0x47);
                key(hwnd, 0x47);
                assert_eq!(s.boolean.borrow().gap, GapFill::Transparent);
                key(hwnd, 0x51);
                assert!(!s.done.get());
                assert_eq!(s.intent.get(), Intent::QuickAccess);
                key(hwnd, 0x51);
                key(hwnd, VK_RETURN.0);
                assert!(s.done.get() && s.accepted.get());
            },
        )
        .unwrap()
        .unwrap();
        assert!(!whole);
        assert_eq!(selected.intent, Intent::Pin);
        assert_eq!(
            selected.screen,
            RECT {
                left: -380,
                top: -180,
                right: -200,
                bottom: -100
            }
        );
        let (eval, gap) = selected.boolean_mask.unwrap();
        assert_eq!(gap, GapFill::Transparent);
        assert!(eval.is_non_rectangular() && !eval.contains(50, 50) && eval.contains(180, 40));
    });
}
