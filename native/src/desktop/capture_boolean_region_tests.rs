//! Private-desktop end-to-end tests for Tab precision, smart Alt boolean operations, and pin hit pass-through.
use super::*;
use crate::desktop::capture_boolean_mask_delivery::{apply_mask_to_outcome, effective_mode};
use crate::desktop::workspace_window_fixture::with_private_input_desktop;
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

#[test]
fn masked_boolean_pin_hit_region_passes_through_hole_and_gap_and_routes_sdr() {
    let mut region = BooleanRegion::new([200, 100]);
    for (op, rect) in [
        (BooleanOp::Union, [0, 0, 80, 40]),
        (BooleanOp::Subtract, [20, 10, 40, 30]),
        (BooleanOp::Union, [100, 0, 140, 40]),
    ] {
        region.push_step(Step { op, rect });
    }
    let eval = region.evaluate(None);
    assert_eq!(
        effective_mode(
            crate::capture_dynamic::Mode::Auto,
            Some(&(eval.clone(), GapFill::Transparent)),
        ),
        crate::capture_dynamic::Mode::Sdr
    );
    assert_eq!(
        effective_mode(crate::capture_dynamic::Mode::Auto, None),
        crate::capture_dynamic::Mode::Auto
    );

    let mut pixels = vec![42u8; 140 * 40 * 4];
    pixels.chunks_exact_mut(4).for_each(|px| px[3] = 255);
    let outcome = crate::capture_dynamic::Outcome {
        backend: crate::capture_dynamic::Backend::Gdi,
        frame: crate::capture_dynamic::Frame::Sdr(crate::capture_color::SdrFrame {
            width: 140,
            height: 40,
            pixels: pixels.into(),
        }),
        reason: None,
        downgraded: false,
        display: None,
        diagnostic: None,
    };
    let masked =
        apply_mask_to_outcome(outcome, &(eval, GapFill::Transparent), &Default::default()).unwrap();
    let crate::capture_dynamic::Frame::Sdr(frame) = masked.frame else {
        unreachable!()
    };
    let image = crate::desktop::image::Image {
        width: frame.width,
        height: frame.height,
        pixels: frame.pixels,
    };

    let _hit = crate::desktop::hit_region::HitRegion::prepare(&image).unwrap();
    let hits = |mask: &crate::alpha_region::AlphaRegion, x: i32, y: i32| {
        mask.rectangles
            .iter()
            .any(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
    };
    let mask = crate::alpha_region::build(image.width, image.height, &image.pixels).unwrap();
    assert!(hits(&mask, 10, 20) && hits(&mask, 120, 20));
    assert!(!hits(&mask, 30, 20) && !hits(&mask, 90, 20));

    let mut ann = vec![0u8; 140 * 40 * 4];
    ann[(20 * 140 + 30) * 4 + 3] = 255;
    ann[(20 * 140 + 90) * 4 + 3] = 255;
    let layered =
        crate::alpha_region::build_layers(image.width, image.height, &image.pixels, Some(&ann))
            .unwrap();
    assert!(hits(&layered, 30, 20) && hits(&layered, 90, 20));
}
