//! Modeless navigation remains available while background work completes.
use super::*;

#[test]
fn background_work_allows_scope_navigation_and_preserves_receiver_input() {
    unsafe {
        let f = Fixture::new(true, false);
        let link = invitation().envelope().link().unwrap();
        f.popup.model.parsed(&link);
        for kind in 0..4 {
            {
                let mut v = f.view.borrow_mut();
                v.sender.busy = kind == 0;
                v.account.busy = kind == 1;
                v.projection.busy = kind == 2;
                v.editing.busy = kind == 3;
            }
            f.command(109);
            assert!(!f.popup.model.public.get());
            assert!(f.text().is_empty());
            f.command(110);
            assert!(f.popup.model.public.get());
            assert_eq!(f.text(), link);
            assert!(f.popup.model.account_envelope.borrow().is_some());
            assert!(f.view.borrow().request.is_none());
        }
    }
}

#[test]
fn first_show_has_exactly_one_input_view_without_needing_a_tab_click() {
    unsafe {
        for receive in [false, true] {
            for qr in [false, true] {
                let f = Fixture::new(receive, qr);
                let visible =
                    |id| IsWindowVisible(GetDlgItem(Some(f.hwnd()), id).unwrap()).as_bool();
                assert_eq!(visible(101), !qr, "link visibility on first show");
                assert_eq!(
                    visible(103),
                    receive && qr,
                    "image picker visibility on first show"
                );
                assert!(!visible(106), "empty QR must not cover the receiver");
                assert!(!visible(102), "empty status must not overlap input");
                f.command(if qr { 105 } else { 104 });
                assert_eq!(visible(101), qr);
                assert_eq!(visible(103), receive && !qr);
            }
        }
    }
}

#[test]
fn background_sync_and_message_pump_do_not_repaint_or_disable_share_navigation() {
    unsafe {
        let f = Fixture::new(false, true);
        f.view.borrow_mut().account.bindings.push(invitation());
        f.popup.refresh();
        let settle = || {
            for _ in 0..256 {
                let mut message = MSG::default();
                if !PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    return;
                }
                if !f.popup.translate(&message) {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            panic!("share message queue did not become idle");
        };
        settle();
        for n in 0..16 {
            {
                let mut v = f.view.borrow_mut();
                v.sender.busy = n % 2 == 0;
                v.editing.busy = n % 2 != 0;
                v.account.busy = n % 3 == 0;
            }
            f.popup.refresh();
            for id in [101, 103, 104, 105, 109, 110, 1] {
                let control = GetDlgItem(Some(f.hwnd()), id).unwrap();
                assert!(IsWindowEnabled(control).as_bool());
                assert!(
                    !GetUpdateRect(control, None, false).as_bool(),
                    "background invalidated {id}"
                );
            }
            assert!(!GetUpdateRect(f.hwnd(), None, false).as_bool());
            settle();
        }
    }
}

#[test]
fn deferred_create_is_cancelled_by_close_or_explicit_action() {
    unsafe {
        for close in [false, true] {
            let f = Fixture::new(false, true);
            f.popup.model.create_pending.set(true);
            f.view.borrow_mut().sender.busy = true;
            f.popup.refresh();
            assert!(f.view.borrow().request.is_none());
            if close {
                SendMessageW(f.hwnd(), WM_CLOSE, None, None);
            } else {
                f.command(108);
            }
            f.view.borrow_mut().sender.busy = false;
            f.popup.refresh();
            assert!(!f.popup.model.create_pending.get());
            assert!(f.view.borrow().request.is_none());
        }
    }
}

#[test]
fn completed_import_releases_navigation_while_unrelated_sync_is_busy() {
    unsafe {
        for public in [false, true] {
            let f = Fixture::new(true, false);
            f.popup.model.public.set(public);
            if public {
                f.popup
                    .model
                    .parsed(&invitation().envelope().link().unwrap());
            }
            f.popup.model.account_import.set(true);
            f.view.borrow_mut().sender.busy = true;
            f.popup.refresh();
            assert!(!f.popup.model.account_import.get());
            for id in [101, 104, 105, 109, 110] {
                assert!(IsWindowEnabled(GetDlgItem(Some(f.hwnd()), id).unwrap()).as_bool());
            }
            assert!(f.view.borrow().request.is_none());
        }
    }
}
