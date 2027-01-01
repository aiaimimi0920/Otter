//! Host integration regression: recording direct-save toast avoids real quick-access dock cards and ear.
use super::*;
use crate::desktop::{image::Image, quick_access_dock as dock, workspace_window_fixture, State};
use otter_core::wave3_prefs::{DockCorner, QuickAccessPrefs};
use windows::Win32::Foundation::{POINT, RECT};

#[test]
fn direct_save_toast_avoids_real_cards_and_ear_for_either_recording_width() {
    otter_record_ui::install_toast_position(dock::toast_position);
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            unsafe { dock::shutdown() }
        }
    }
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _reset = Reset;
        let owner = crate::desktop::Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("ux fixture"),
                WS_POPUP,
                0,
                0,
                16,
                16,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let state = State::new(None, false).unwrap();
        let anchor = RECT {
            left: 30,
            top: 20,
            right: 62,
            bottom: 52,
        };
        let bounds = |animation| {
            let (x, y, w, h) = direct_toast::compute_bounds(anchor, owner.0, animation);
            RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            }
        };
        let initial = bounds(false);
        let image = Image {
            width: 32,
            height: 32,
            pixels: vec![255; 32 * 32 * 4].into(),
        };
        dock::enqueue(owner.0, &state, image, POINT { x: 30, y: 20 }, None, None).unwrap();
        for corner in DockCorner::ALL {
            dock::apply_prefs(QuickAccessPrefs {
                corner,
                ..Default::default()
            });
            let (cards, ear, ..) = dock::test_snapshot();
            assert_eq!(cards.len(), 1);
            if corner == DockCorner::BottomRight {
                assert_ne!(bounds(false), initial);
            }
            for toast in [bounds(false), bounds(true)] {
                for &hwnd in &[cards[0], ear] {
                    let mut r = RECT::default();
                    GetWindowRect(hwnd, &mut r).unwrap();
                    assert!(
                        r.right <= toast.left
                            || r.left >= toast.right
                            || r.bottom <= toast.top
                            || r.top >= toast.bottom,
                        "{corner:?} {toast:?} overlaps {r:?}"
                    );
                }
            }
        }
        let _capture = dock::CaptureSuspendGuard::enter();
        assert_eq!(bounds(false), initial);
    });
}
