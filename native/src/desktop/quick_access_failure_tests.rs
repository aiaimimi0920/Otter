//! A failed card action must keep the original image usable and say why it failed.
use super::*;
use crate::desktop::{
    quick_access_dock as dock,
    quick_access_input::{button_rect, thumb_rect},
    workspace_window_fixture::with_private_input_desktop,
    State,
};
use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL, HWND, POINT, RECT, WPARAM};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetForegroundWindow, GetWindowTextW, IsWindowVisible,
};

#[test]
fn clipboard_failures_distinguish_contention_sequence_and_write_errors() {
    use clipboard::Attempt::{Busy, Finished};
    for (result, expected) in [
        (Ok(Busy(E_ACCESSDENIED.into())), "qa-notice-clipboard-busy"),
        (Ok(Finished(None)), "qa-notice-clipboard-unconfirmed"),
        (Err(E_FAIL.into()), "qa-notice-clipboard-write"),
    ] {
        assert!(
            matches!(copy_receipt(result), Receipt::Failed(key) if key == expected),
            "{expected}"
        );
    }
    assert!(matches!(
        copy_receipt(Ok(Finished(Some(1)))),
        Receipt::Copied
    ));
}

struct Reset;
impl Drop for Reset {
    fn drop(&mut self) {
        unsafe { dock::shutdown() };
    }
}

#[test]
fn mirrored_capture_is_lazy_and_hover_opens_once_without_history_or_focus() {
    with_private_input_desktop(|| unsafe {
        let _reset = Reset;
        let state = State::new(None, false).unwrap();
        let image = Image {
            width: 32,
            height: 32,
            pixels: vec![255; 32 * 32 * 4].into(),
        };
        dock::mirror_copy(&state, image.clone(), POINT::default());
        assert_eq!(dock::test_snapshot().4, 0);
        let prefs = otter_core::wave3_prefs::QuickAccessPrefs {
            corner: otter_core::wave3_prefs::DockCorner::TopCenter,
            mirror_captures: true,
            max_count: 1,
            ..Default::default()
        };
        state.quick_access_prefs.set(prefs);
        dock::apply_prefs(prefs);
        let foreground = GetForegroundWindow();
        for _ in 0..2 {
            dock::mirror_copy(&state, image.clone(), POINT::default());
        }
        let (cards, ear, expanded, _, len, recycled) = dock::test_snapshot();
        assert!(cards.is_empty() && !expanded && IsWindowVisible(ear).as_bool());
        assert_eq!((len, recycled), (1, 0));
        DOCK.with_borrow(|d| {
            assert!(d.items[0]
                .payload
                .image()
                .unwrap()
                .pixels
                .same_storage(&image.pixels));
            assert!(d.items[0].thumb.is_none() && d.items[0].preview_pending);
        });
        dock::on_ear_hover(true);
        DOCK.with_borrow_mut(|d| d.epoch -= Duration::from_millis(150));
        dock::on_timer();
        let (cards, _, expanded, ..) = dock::test_snapshot();
        assert!(expanded && IsWindowVisible(cards[0]).as_bool());
        assert!(DOCK.with_borrow(|d| d.items[0].thumb.is_some()));
        dock::on_ear_click();
        dock::on_ear_hover(false);
        DOCK.with_borrow_mut(|d| d.epoch -= Duration::from_secs(30));
        dock::on_timer();
        assert_eq!(
            DOCK.with_borrow(|d| d.model.expansion()),
            otter_core::quick_access_model::Expansion::Locked
        );
        assert!(IsWindowVisible(cards[0]).as_bool());
        dock::on_ear_hover(true);
        dock::on_ear_click();
        dock::on_timer();
        assert!(!dock::test_snapshot().2);
        dock::on_ear_hover(false);
        dock::on_ear_click();
        DOCK.with_borrow_mut(|d| d.epoch -= Duration::from_secs(30));
        dock::on_timer();
        assert!(
            dock::test_snapshot().2,
            "click is sticky beyond the idle delay"
        );
        dock::on_ear_click();
        dock::on_ear_hover(true);
        DOCK.with_borrow_mut(|d| d.epoch -= Duration::from_millis(150));
        dock::on_timer();
        assert!(dock::test_snapshot().2);
        dock::on_ear_hover(false);
        DOCK.with_borrow_mut(|d| d.epoch -= Duration::from_secs(30));
        dock::on_timer();
        assert!(!dock::test_snapshot().2);
        assert_eq!(GetForegroundWindow(), foreground);
        assert!(state.capture_history.borrow().captures.is_empty());
    });
}

#[test]
fn clipboard_cards_are_opt_in_session_only_and_keep_exact_text() {
    use crate::desktop::quick_access_input::action_rect;
    use dock::{admission, DockAction, Payload};
    with_private_input_desktop(|| unsafe {
        let _reset = Reset;
        let state = State::new(None, false).unwrap();
        let content = "中文🦦\r\n  keep this\t";
        let insert =
            || admission::clipboard(&state, Payload::Text(content.into()), POINT::default());
        insert();
        assert!(test_card_ids().is_empty());
        let prefs = otter_core::wave3_prefs::QuickAccessPrefs {
            collect_clipboard: true,
            max_count: 2,
            ..Default::default()
        };
        state.quick_access_prefs.set(prefs);
        dock::apply_prefs(prefs);
        let image = Image {
            width: 16,
            height: 16,
            pixels: vec![255; 16 * 16 * 4].into(),
        };
        admission::clipboard(&state, Payload::Image(image), POINT::default());
        insert();
        let before = test_card_ids();
        insert();
        assert_eq!(test_card_ids(), before);
        assert_eq!(before.len(), 2);
        assert!(!test_snapshot().2);
        dock::on_ear_click();
        let (cards, ..) = test_snapshot();
        assert_eq!(cards.len(), 2);
        let hwnd = DOCK.with_borrow(|d| {
            assert!(d.items[0].thumb.is_none() && d.items[1].thumb.is_some());
            d.cards
                .iter()
                .find(|c| c.item_id == before[0])
                .unwrap()
                .hwnd
        });
        assert!(IsWindowVisible(hwnd).as_bool());
        let mut rc = RECT::default();
        GetClientRect(hwnd, &mut rc).unwrap();
        for button in [CardButton::Copy, CardButton::Pin, CardButton::Delete] {
            let pt = center(action_rect(
                rc.right,
                rc.bottom,
                GetDpiForWindow(hwnd),
                button,
                true,
            ));
            dock::on_card_down(hwnd, before[0], pt);
            dock::on_card_up(hwnd, before[0], pt, WPARAM(0));
        }
        let actions = dock::take_actions();
        assert!(
            matches!(&actions[..], [DockAction::CopyText {text: a, ..}, DockAction::PinText {text: b, ..}] if &**a == content && a == b)
        );
        assert_eq!(test_card_ids(), [before[1]]);
        assert!(dock::pop_recycle().is_none());
        assert!(state.capture_history.borrow().captures.is_empty());
    });
}

unsafe fn enqueue(state: &State, seed: u8) -> u64 {
    let image = Image {
        width: 32,
        height: 32,
        pixels: vec![seed; 32 * 32 * 4].into(),
    };
    dock::enqueue(HWND::default(), state, image, POINT::default(), None, None).unwrap();
    test_card_ids()[0]
}

fn center(rc: RECT) -> POINT {
    POINT {
        x: (rc.left + rc.right) / 2,
        y: (rc.top + rc.bottom) / 2,
    }
}

unsafe fn click(id: u64, btn: CardButton) {
    let hwnd = test_snapshot().0[0];
    let mut rc = RECT::default();
    GetClientRect(hwnd, &mut rc).unwrap();
    let pt = center(button_rect(rc.right, rc.bottom, GetDpiForWindow(hwnd), btn));
    dock::on_card_down(hwnd, id, pt);
    dock::on_card_up(hwnd, id, pt, WPARAM(0));
}

unsafe fn check_notice(id: u64, key: &'static str) {
    let notice = test_notice(id).expect("failure on source card");
    let mut label = [0u16; 128];
    let n = GetWindowTextW(notice, &mut label) as usize;
    let text = String::from_utf16_lossy(&label[..n]);
    assert!(text.contains(crate::ui_text::text(key)), "{key}: {text}");
    assert!(IsWindowVisible(notice).as_bool());
    assert!(!test_delivery_pending(id));
    assert_eq!(test_card_ids(), [id]);
    assert_eq!(test_snapshot().5, 0);
}

#[test]
fn failed_card_actions_keep_identity_feedback_and_retry_without_duplicate_history() {
    with_private_input_desktop(|| unsafe {
        let _reset = Reset;
        let state = State::new(None, false).unwrap();
        let id = enqueue(&state, 99);
        let hwnd = test_snapshot().0[0];
        dock::track_card_menu(hwnd, id, POINT::default(), |_, _, _| Err(E_FAIL.into()));
        check_notice(id, "qa-notice-menu");

        DOCK.with_borrow_mut(|d| d.protected = true);
        let mut rc = RECT::default();
        GetClientRect(hwnd, &mut rc).unwrap();
        let mut pt = center(thumb_rect(rc.right, rc.bottom, GetDpiForWindow(hwnd)));
        dock::on_card_down(hwnd, id, pt);
        pt.x += 12;
        dock::on_card_move(hwnd, id, pt);
        dock::on_card_up(hwnd, id, pt, WPARAM(0));
        check_notice(id, "qa-notice-review");
        assert!(!DOCK.with_borrow(|d| d.drag.is_busy()));

        click(id, CardButton::Pin);
        click(id, CardButton::Pin);
        assert_eq!(dock::take_actions().len(), 1);
        promote(id, || Err(E_FAIL.into()));
        check_notice(id, "qa-notice-pin");
        click(id, CardButton::Delete);
        let refused = dock::pop_recycle().unwrap();
        assert_eq!(refused.id, id);
        assert_eq!(refused.payload.image().unwrap().pixels[0], 99);
        assert!(recycle_failed(refused));
        check_notice(id, "qa-notice-recycle");

        click(id, CardButton::PinEdit);
        assert_eq!(dock::take_actions().len(), 1);
        promote(id, || Ok(()));
        assert!(test_card_ids().is_empty());
        assert_eq!(state.capture_history.borrow().captures.len(), 1);
    });
}

#[test]
fn refused_eviction_never_overwrites_or_labels_a_newer_card() {
    with_private_input_desktop(|| unsafe {
        let _reset = Reset;
        let state = State::new(None, false).unwrap();
        dock::apply_prefs(otter_core::wave3_prefs::QuickAccessPrefs {
            max_count: 1,
            ..Default::default()
        });
        let old = enqueue(&state, 10);
        let new = enqueue(&state, 20);
        let refused = dock::pop_recycle().unwrap();
        assert_eq!(refused.id, old);
        assert!(!recycle_failed(refused));
        finish_card(old, Receipt::Failed("qa-notice-worker"));
        assert!(test_notice(new).is_none());
        assert_eq!(test_card_ids(), [new]);
        assert_eq!(state.capture_history.borrow().captures.len(), 2);
    });
}
