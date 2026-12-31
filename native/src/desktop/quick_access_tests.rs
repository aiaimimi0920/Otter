//! Private-desktop HWND integration tests for Quick Access (Scheme A).
use super::{
    application::Application,
    document_window::DocumentWindow,
    image::Image,
    quick_access_dock::{self, CaptureSuspendGuard, Receipt},
    quick_access_input::{button_rect, lock_badge_rect, CardButton},
    workspace_window_fixture::with_private_input_desktop,
    State,
};
use crate::win_prelude::foundation::*;
use crate::win_prelude::windowsandmessaging::*;
use otter_core::wave3_prefs::{AfterCaptureAction, AutoFoldTimeout, QuickAccessPrefs};
use windows::core::w;
use windows::Win32::Foundation::ERROR_BUSY;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;

struct DockReset;
impl Drop for DockReset {
    fn drop(&mut self) {
        unsafe { quick_access_dock::shutdown() };
    }
}

fn sample_image(w: u32, h: u32, seed: u8) -> Image {
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    for (i, px) in pixels.chunks_exact_mut(4).enumerate() {
        px[0] = seed.wrapping_add(i as u8);
        px[1] = 0x80;
        px[2] = 0xFF;
        px[3] = 255;
    }
    Image {
        width: w,
        height: h,
        pixels: pixels.into(),
    }
}

// Showing the host can create an IME window even without a focus request.
// Each case releases its HWNDs and exits its input thread before desktop closure.
unsafe fn host_window() -> super::Window {
    super::Window(
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("quick-access-fixture"),
            WS_POPUP | WS_VISIBLE,
            20,
            20,
            120,
            80,
            None,
            None,
            None,
            None,
        )
        .unwrap(),
    )
}

fn center(rc: RECT) -> Option<LPARAM> {
    Some(LPARAM(
        ((rc.left + rc.right) / 2 | (((rc.top + rc.bottom) / 2) << 16)) as isize,
    ))
}

unsafe fn bounds(hwnd: HWND) -> RECT {
    let mut rc = RECT::default();
    GetWindowRect(hwnd, &mut rc).unwrap();
    rc
}

unsafe fn assert_tip_above(cards: &[HWND], tip: HWND) {
    assert!(IsWindowVisible(tip).as_bool());
    for &card in cards {
        let mut cursor = card;
        while cursor != tip {
            cursor = GetWindow(cursor, GW_HWNDPREV).expect("tip must precede every card");
        }
    }
}

#[test]
fn quick_access_windows_are_non_activating_topmost_and_capture_excluded() {
    with_private_input_desktop(|| unsafe {
        let _reset = DockReset;
        let host = host_window();
        let _ = SetForegroundWindow(host.0);
        let fg_before = GetForegroundWindow();
        let state = State::new(None, false).unwrap();

        quick_access_dock::enqueue(
            host.0,
            &state,
            sample_image(64, 40, 1),
            POINT { x: 40, y: 40 },
            None,
            None,
        )
        .unwrap();
        quick_access_dock::enqueue(
            host.0,
            &state,
            sample_image(64, 40, 2),
            POINT { x: 80, y: 80 },
            None,
            None,
        )
        .unwrap();

        let (cards, ear, expanded, suspended, len, recycles) = quick_access_dock::test_snapshot();
        assert!(expanded && !suspended);
        assert_eq!(len, 2);
        assert_eq!(recycles, 0);
        assert_eq!(cards.len(), 2);
        assert!(!ear.is_invalid() && IsWindow(Some(ear)).as_bool());

        let hover_copy = |card| {
            let mut rc = RECT::default();
            GetClientRect(card, &mut rc).unwrap();
            let copy = button_rect(rc.right, rc.bottom, GetDpiForWindow(card), CardButton::Copy);
            SendMessageW(card, WM_MOUSEMOVE, None, center(copy));
        };
        hover_copy(cards[0]);
        let tip = FindWindowW(w!("Otter.Native.QuickAccessTip"), None).unwrap();
        assert_tip_above(&cards, tip);
        let first = bounds(tip);
        quick_access_dock::sync_windows();
        assert_tip_above(&cards, tip);
        hover_copy(cards[1]);
        assert_ne!(first.top, bounds(tip).top);
        assert_tip_above(&cards, tip);
        SendMessageW(cards[1], WM_MOUSELEAVE, None, None);
        assert!(!IsWindowVisible(tip).as_bool());

        let badge = center(lock_badge_rect(GetDpiForWindow(cards[1])));
        SendMessageW(cards[1], WM_LBUTTONDOWN, None, badge);
        SendMessageW(cards[1], WM_LBUTTONUP, None, badge);
        SendMessageW(ear, WM_LBUTTONUP, None, None);
        assert!(!IsWindowVisible(cards[0]).as_bool());
        assert!(IsWindowVisible(cards[1]).as_bool());
        SendMessageW(ear, WM_LBUTTONUP, None, None);
        let menu = quick_access_dock::card_menu();
        assert_eq!(
            menu.iter().map(|i| i.command).collect::<Vec<_>>(),
            [3, 1, 2]
        );
        assert!(menu.iter().all(|i| i.enabled && !i.label.is_empty()));

        // A private desktop cannot acquire foreground. Exercise the real menu pump
        // with its initial foreground unchanged and stop before clipboard publication.
        for key in [0x28, 0x0d, 0x1b] {
            PostMessageW(Some(cards[0]), WM_KEYDOWN, WPARAM(key), LPARAM(0)).unwrap();
        }
        let id = GetWindowLongPtrW(cards[0], GWLP_USERDATA) as u64;
        quick_access_dock::track_card_menu(cards[0], id, POINT { x: 12, y: 12 }, |h, items, pt| {
            crate::native_menu::cascade::run_auto_width(h, items, pt, fg_before)
        });
        assert!(matches!(
            quick_access_dock::take_actions().as_slice(),
            [super::quick_access_actions::DockAction::CopyImage {
                id: 2,
                beautify: true,
                ..
            }]
        ));

        let required = (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST).0;
        for hwnd in cards.into_iter().chain(std::iter::once(ear)) {
            assert!(IsWindowVisible(hwnd).as_bool());
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            assert_eq!(ex & required, required);
            assert_eq!(
                SendMessageW(hwnd, WM_MOUSEACTIVATE, None, None).0 as u32,
                MA_NOACTIVATE
            );
            let mut affinity = 0u32;
            GetWindowDisplayAffinity(hwnd, &mut affinity).unwrap();
            assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        }
        assert_eq!(GetForegroundWindow(), fg_before);
    });
}

#[test]
fn capture_suspend_guard_hides_all_quick_access_hwnds_and_freezes_countdown() {
    with_private_input_desktop(|| unsafe {
        let _reset = DockReset;
        let host = host_window();
        let state = State::new(None, false).unwrap();
        quick_access_dock::enqueue(
            host.0,
            &state,
            sample_image(32, 24, 9),
            POINT { x: 10, y: 10 },
            None,
            None,
        )
        .unwrap();
        let (cards, ear, _, suspended, _, _) = quick_access_dock::test_snapshot();
        assert!(!suspended);
        assert!(IsWindowVisible(ear).as_bool());
        assert!(cards.iter().all(|&h| IsWindowVisible(h).as_bool()));

        SendMessageW(cards[0], WM_MOUSEMOVE, None, Some(LPARAM(0x00100010)));
        let g1 = CaptureSuspendGuard::enter();
        let g2 = CaptureSuspendGuard::enter();
        let (cards_s, ear_s, _, suspended_s, _, _) = quick_access_dock::test_snapshot();
        assert!(suspended_s);
        assert!(!IsWindowVisible(ear_s).as_bool());
        assert!(cards_s.iter().all(|&h| !IsWindowVisible(h).as_bool()));

        drop(g2);
        let (_, _, _, still_suspended, _, _) = quick_access_dock::test_snapshot();
        assert!(still_suspended);
        assert!(!IsWindowVisible(ear_s).as_bool());

        drop(g1);
        let (cards_r, ear_r, _, suspended_r, _, _) = quick_access_dock::test_snapshot();
        assert!(!suspended_r);
        assert!(IsWindowVisible(ear_r).as_bool());
        assert!(cards_r.iter().all(|&h| IsWindowVisible(h).as_bool()));
    });
}

#[test]
fn quick_access_burst_reserves_history_before_evicting_and_rejects_overflow() {
    with_private_input_desktop(|| unsafe {
        let _reset = DockReset;
        let host = host_window();
        let state = State::new(None, false).unwrap();
        let _guard = CaptureSuspendGuard::enter();
        let enqueue = |i| {
            quick_access_dock::enqueue(
                host.0,
                &state,
                sample_image(8, 8, i),
                POINT::default(),
                None,
                None,
            )
        };
        for i in 0..20 {
            enqueue(i).unwrap();
        }
        let active = quick_access_dock::test_card_ids();
        assert_eq!(active, [20, 19, 18, 17, 16]);
        assert_eq!(quick_access_dock::test_snapshot().5, 15);
        state
            .capture_history
            .borrow_mut()
            .capture("ordinary".into(), sample_image(8, 8, 99));
        assert_eq!(
            enqueue(20).unwrap_err().code(),
            windows::core::HRESULT::from_win32(ERROR_BUSY.0)
        );
        assert_eq!(quick_access_dock::test_card_ids(), active);
        assert_eq!(quick_access_dock::test_snapshot().5, 15);
        let history = state.capture_history.borrow();
        assert_eq!(history.captures.len(), 21);
        assert_eq!(history.captures.back().unwrap().id, "ordinary");
        for (i, c) in history.captures.iter().take(20).enumerate() {
            assert_eq!(c.image.pixels[0], i as u8);
        }
    });
}

#[test]
fn copy_and_save_expire_only_feedback_and_retain_cards_and_history() {
    with_private_input_desktop(|| unsafe {
        let _reset = DockReset;
        let host = host_window();
        let state = State::new(None, false).unwrap();
        for seed in [1, 2] {
            quick_access_dock::enqueue(
                host.0,
                &state,
                sample_image(48, 32, seed),
                POINT::default(),
                None,
                None,
            )
            .unwrap();
        }
        // This fixture has no Application pump: both originals stay in the history queue.
        let pending_ids = || {
            state
                .capture_history
                .borrow()
                .captures
                .iter()
                .map(|capture| capture.id.clone())
                .collect::<Vec<_>>()
        };
        let originals = pending_ids();
        assert_eq!(originals.len(), 2);
        assert_ne!(originals[0], originals[1]);
        let check_notice = |title, detail| {
            let notice = quick_access_dock::test_notice(2).unwrap();
            let mut label = [0u16; 128];
            let n = GetWindowTextW(notice, &mut label) as usize;
            let label = String::from_utf16_lossy(&label[..n]);
            assert!(label.contains(crate::ui_text::text(title)), "{label}");
            assert!(label.contains(crate::ui_text::text(detail)), "{label}");
            assert!(IsWindowVisible(notice).as_bool());
            notice
        };
        let failed = |reason| (Receipt::Failed(reason), reason, "qa-notice-retry");
        for (receipt, title, detail) in [
            failed("qa-notice-clipboard-busy"),
            failed("qa-notice-folder"),
            (
                Receipt::QrCopied,
                "qa-toast-qr-copied",
                "qa-notice-qr-copied",
            ),
        ] {
            quick_access_dock::finish_card(2, receipt);
            check_notice(title, detail);
            assert!(!quick_access_dock::test_delivery_pending(2), "{title}");
            quick_access_dock::on_timer();
            assert_eq!(quick_access_dock::test_card_ids(), [2, 1]);
        }
        let previous = quick_access_dock::test_notice(2).unwrap();
        for id in [1, 2] {
            quick_access_dock::finish_card(id, Receipt::Copied);
            assert!(quick_access_dock::test_delivery_pending(id));
        }
        assert!(!IsWindow(Some(previous)).as_bool());
        let notice = check_notice("pin-text-copied", "qa-notice-image-copied");
        let root = GetAncestor(notice, GA_ROOT);
        let card = quick_access_dock::test_snapshot().0[0];
        assert_eq!(GetWindow(root, GW_OWNER).unwrap(), card);
        let inset = otter_core::quick_access_model::scale_dip(8, GetDpiForWindow(card));
        for corner in otter_core::wave3_prefs::DockCorner::ALL {
            quick_access_dock::apply_prefs(QuickAccessPrefs {
                corner,
                ..Default::default()
            });
            let (cards, ear, ..) = quick_access_dock::test_snapshot();
            assert_eq!(cards[0], card);
            assert_eq!(quick_access_dock::test_notice(2), Some(notice));
            assert_eq!(bounds(root).right, bounds(card).right - inset);
            assert_eq!(bounds(root).top, bounds(card).top + inset);
            if corner == otter_core::wave3_prefs::DockCorner::TopCenter {
                assert!(bounds(ear).bottom < bounds(card).top);
                assert_eq!(bounds(card).top, bounds(cards[1]).top);
                assert!(bounds(card).right < bounds(cards[1]).left);
            } else {
                assert_eq!(bounds(ear).left < bounds(card).left, corner.left());
                assert_eq!(bounds(card).top < bounds(cards[1]).top, corner.top());
            }
        }
        let mut affinity = 0;
        GetWindowDisplayAffinity(root, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        assert_eq!(quick_access_dock::test_snapshot().4, 2);
        quick_access_dock::test_expire_delivery(Some(1));
        quick_access_dock::on_timer();
        assert_eq!(quick_access_dock::test_card_ids(), [2, 1]);
        assert!(!quick_access_dock::test_delivery_pending(2));
        assert!(!IsWindow(Some(notice)).as_bool());
        quick_access_dock::finish_card(2, Receipt::Saved("saved.png".into()));
        assert!(quick_access_dock::test_delivery_pending(2));
        quick_access_dock::test_expire_delivery(None);
        quick_access_dock::on_timer();
        assert_eq!(quick_access_dock::test_card_ids(), [2, 1]);
        let (_, _, _, _, len, recycled) = quick_access_dock::test_snapshot();
        assert_eq!((len, recycled), (2, 0));
        assert!(quick_access_dock::test_notice(2).is_none());
        quick_access_dock::finish_card(1, Receipt::Copied);
        let retained = quick_access_dock::test_notice(1).unwrap();
        assert!(IsWindowVisible(retained).as_bool());
        let _guard = CaptureSuspendGuard::enter();
        assert!(!IsWindow(Some(retained)).as_bool());
        assert_eq!(pending_ids(), originals);
    });
}

#[test]
fn same_spot_ear_toggle_collapses_and_expands_at_identical_point_without_deleting() {
    with_private_input_desktop(|| unsafe {
        let _reset = DockReset;
        let host = host_window();
        let state = State::new(None, false).unwrap();
        quick_access_dock::enqueue(
            host.0,
            &state,
            sample_image(48, 32, 5),
            POINT { x: 50, y: 50 },
            None,
            None,
        )
        .unwrap();
        let (cards_exp, ear, expanded, _, len_before, recycles_before) =
            quick_access_dock::test_snapshot();
        assert!(expanded);
        assert_eq!(cards_exp.len(), 1);
        let mut exp_rc = RECT::default();
        GetWindowRect(ear, &mut exp_rc).unwrap();

        // Collapse via click message on the ear HWND.
        SendMessageW(ear, WM_LBUTTONUP, None, None);
        let (cards_col, ear_col, expanded_col, _, len_after_fold, recycles_after_fold) =
            quick_access_dock::test_snapshot();
        assert!(!expanded_col);
        assert_eq!(len_after_fold, len_before);
        assert_eq!(recycles_after_fold, recycles_before);
        assert!(cards_col.iter().all(|&h| !IsWindowVisible(h).as_bool()));
        let mut col_rc = RECT::default();
        GetWindowRect(ear_col, &mut col_rc).unwrap();
        let shared_x = (col_rc.left + col_rc.right) / 2;
        let shared_y = (col_rc.top + col_rc.bottom) / 2;
        assert_eq!(col_rc.right, exp_rc.right);
        assert_eq!(col_rc.top, exp_rc.top);
        assert_eq!(col_rc.bottom, exp_rc.bottom);
        assert!(shared_x >= exp_rc.left && shared_x < exp_rc.right);
        assert!(shared_y >= exp_rc.top && shared_y < exp_rc.bottom);

        // Expand back from the exact same ear HWND.
        SendMessageW(ear_col, WM_LBUTTONUP, None, None);
        let (cards_re, _, expanded_re, _, len_re, recycles_re) = quick_access_dock::test_snapshot();
        assert!(expanded_re);
        assert_eq!(len_re, len_before);
        assert_eq!(recycles_re, recycles_before);
        assert!(cards_re.iter().all(|&h| IsWindowVisible(h).as_bool()));
    });
}

#[test]
fn eviction_and_delete_route_to_recycle_bin_while_preserving_capture_history() {
    with_private_input_desktop(|| unsafe {
        let _reset = DockReset;
        let inst = super::workspace_window_fixture::register();
        let state = State::new(None, false).unwrap();
        let doc = DocumentWindow::create(inst, state, false).unwrap();
        let mut app = Application::new(inst, doc);
        let mut prefs = QuickAccessPrefs {
            after_capture: AfterCaptureAction::QuickAccess,
            max_count: 2,
            auto_fold: AutoFoldTimeout::Never,
            ..Default::default()
        };
        quick_access_dock::apply_prefs(prefs);

        let host_hwnd = app.documents[0].window.0;
        let host_state = &app.documents[0].state;
        for seed in [10u8, 20, 30] {
            quick_access_dock::enqueue(
                host_hwnd,
                host_state,
                sample_image(16, 16, seed),
                POINT {
                    x: i32::from(seed),
                    y: 20,
                },
                None,
                None,
            )
            .unwrap();
        }
        // FIFO evicted seed=10; lower max_count to 1 to evict seed=20; then delete seed=30.
        prefs.max_count = 1;
        quick_access_dock::apply_prefs(prefs);
        quick_access_dock::test_hover_ignores_escape_until_delete_clicked();

        assert_eq!(quick_access_dock::test_snapshot().4, 0);
        let (_, _, queued_history) = app.test_quick_access_state();
        assert_eq!(queued_history, 3);

        // Drain all 3 queued Recycle Bin items through the real Application save_job owner.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            app.test_pump_quick_access().unwrap();
            let (_, _, _, _, _, remaining_recycles) = quick_access_dock::test_snapshot();
            let (saving, _, _) = app.test_quick_access_state();
            if remaining_recycles == 0 && !saving {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timed out draining Quick Access recycle items (left={remaining_recycles})"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        let (_, recycle_count, history_count) = app.test_quick_access_state();
        assert_eq!(recycle_count, 3);
        assert_eq!(history_count, 3);
    });
}

#[test]
fn toast_position_never_overlaps_visible_quick_access_cards_or_ear() {
    with_private_input_desktop(|| unsafe {
        let _reset = DockReset;
        let host = host_window();
        let state = State::new(None, false).unwrap();
        quick_access_dock::enqueue(
            host.0,
            &state,
            sample_image(64, 40, 77),
            POINT { x: 100, y: 100 },
            None,
            None,
        )
        .unwrap();
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        let (tx, ty) = quick_access_dock::toast_position(work, 96, 336, 54, 16);
        let (cards, ear, _, _, _, _) = quick_access_dock::test_snapshot();
        let toast = RECT {
            left: tx,
            top: ty,
            right: tx + 336,
            bottom: ty + 54,
        };
        let overlaps = |a: RECT, b: RECT| {
            a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
        };
        let mut ear_rc = RECT::default();
        GetWindowRect(ear, &mut ear_rc).unwrap();
        assert!(!overlaps(toast, ear_rc));
        for card in cards {
            let mut crc = RECT::default();
            GetWindowRect(card, &mut crc).unwrap();
            assert!(!overlaps(toast, crc));
        }
    });
}
