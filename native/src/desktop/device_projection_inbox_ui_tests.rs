//! Real menus and hidden initiating windows; data uses original-contract fixtures, without networking/dialog display.
use super::*;
use crate::{desktop::device_authorization_ui::projection as inbox, projection_delivery::Inbox};
use std::sync::Arc;
const ORIGIN: &str = "https://loom.example";
#[path = "device_projection_recovery_ui_tests.rs"]
mod recovery;

struct Menu(HMENU);
impl Menu {
    unsafe fn new(state: &State) -> Self {
        let menu = Self(CreatePopupMenu().unwrap());
        append_menu(menu.0, state).unwrap();
        menu
    }

    unsafe fn enabled(&self, command: usize) -> Option<bool> {
        let flags = GetMenuState(self.0, command as u32, MF_BYCOMMAND);
        (flags != u32::MAX).then_some(flags & MF_GRAYED.0 == 0)
    }
}
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

fn entry(accepted: bool) -> Arc<crate::projection_delivery::Invitation> {
    let mut value = crate::projection_delivery::tests::invitation(ORIGIN, accepted);
    value["sourceName"] = serde_json::json!("A&B".repeat(100));
    Arc::new(
        Inbox::parse(
            &serde_json::to_vec(&serde_json::json!({"invitations":[value]})).unwrap(),
            ORIGIN,
        )
        .unwrap()
        .into_entries()
        .pop()
        .unwrap(),
    )
}
#[test]
fn real_projection_menu_and_queue_keep_shared_state_identity_and_bounded_labels() {
    unsafe {
        let window = window();
        let state = State::new(None, false).unwrap();
        let pending = entry(false);
        let accepted = entry(true);
        let mut view = state.authorization.borrow_mut();
        view.origin = Some(ORIGIN.into());
        view.projection.entries = vec![pending.clone(), accepted.clone()];
        drop(view);
        let menu = Menu::new(&state);
        for command in [
            inbox::REFRESH,
            inbox::REJECT_BASE,
            inbox::ACCEPT_BASE,
            inbox::REATTACH_BASE + 1,
        ] {
            assert_eq!(menu.enabled(command), Some(true), "command {command:#x}");
            assert!(crate::desktop::application::handles(command));
            assert!(crate::desktop::group_lock::allows(command));
        }
        assert_eq!(menu.enabled(inbox::REJECT_BASE + 1), None);
        assert_eq!(menu.enabled(inbox::ACCEPT_BASE + 1), None);
        assert!(matches!(
            inbox::request(&state.authorization.borrow(), inbox::REATTACH_BASE + 1),
            Ok(inbox::Request::Reattach(selected)) if Arc::ptr_eq(&selected, &accepted)
        ));
        assert!(matches!(
            inbox::request(&state.authorization.borrow(), inbox::ACCEPT_BASE),
            Ok(inbox::Request::Accept(selected)) if Arc::ptr_eq(&selected, &pending)
        ));
        let mut label = [0u16; 512];
        let length = GetMenuStringW(
            menu.0,
            inbox::REJECT_BASE as u32,
            Some(&mut label),
            MF_BYCOMMAND,
        );
        let label = String::from_utf16(&label[..length as usize]).unwrap();
        assert!(label.contains("&&") && label.contains('…') && label.len() < 256);
        drop(menu);
        execute(window.0, &state, inbox::REFRESH).unwrap();
        assert!(matches!(
            state.authorization.borrow_mut().request.take(),
            Some(Request::Projection(inbox::Request::Refresh))
        ));
        execute(window.0, &state, inbox::REJECT_BASE).unwrap();
        assert!(matches!(state.authorization.borrow_mut().request.take(),
            Some(Request::Projection(inbox::Request::Reject(selected))) if Arc::ptr_eq(&selected, &pending)));
    }
}
#[test]
fn projection_menu_and_requests_reject_busy_closed_cross_origin_and_accepted_candidates() {
    unsafe {
        let state = State::new(None, false).unwrap();
        for case in [
            "closed",
            "authorization busy",
            "inbox busy",
            "queued request",
            "cross origin",
            "accepted",
            "no origin",
            "account busy",
            "targets busy",
            "paused",
        ] {
            let mut view = state.authorization.borrow_mut();
            *view = View::default();
            let accepted = case == "accepted";
            view.origin = Some(ORIGIN.into());
            view.projection.entries = vec![entry(accepted)];
            match case {
                "closed" => view.closed = true,
                "authorization busy" => view.busy = true,
                "inbox busy" => view.projection.busy = true,
                "queued request" => view.request = Some(Request::Cancel),
                "cross origin" => view.origin = Some("https://other.example".into()),
                "accepted" => {}
                "no origin" => view.origin = None,
                "account busy" => view.account.busy = true,
                "targets busy" => view.targets.busy = true,
                "paused" => view.consent.install_paused(true),
                _ => unreachable!(),
            }
            let can_refresh = accepted || case == "cross origin";
            assert_eq!(
                inbox::request(&view, inbox::REFRESH).is_ok(),
                can_refresh,
                "{case}"
            );
            let expected_error = if can_refresh {
                "Projection selection expired"
            } else {
                "Projection inbox unavailable"
            };
            for command in [inbox::REJECT_BASE, inbox::ACCEPT_BASE] {
                let error = inbox::request(&view, command).err().expect(case);
                assert_eq!(error.message(), expected_error, "{case}: {command:#x}");
            }
            drop(view);
            let menu = Menu::new(&state);
            assert_eq!(menu.enabled(inbox::REFRESH), Some(can_refresh), "{case}");
            for command in [inbox::REJECT_BASE, inbox::ACCEPT_BASE] {
                assert_eq!(
                    menu.enabled(command),
                    (!accepted).then_some(false),
                    "{case}: {command:#x}"
                );
            }
            assert_eq!(
                menu.enabled(inbox::REATTACH_BASE),
                accepted.then_some(true),
                "{case}"
            );
        }
    }
}
#[test]
fn workspace_reset_discards_projection_request_but_preserves_unrelated_authorization_intent() {
    let mut view = View::default();
    view.projection.entries.push(entry(false));
    view.request = Some(Request::Projection(inbox::Request::Refresh));
    inbox::reset(&mut view);
    assert!(view.request.is_none() && view.projection.entries.is_empty());
    view.request = Some(Request::Cancel);
    inbox::reset(&mut view);
    assert!(matches!(view.request, Some(Request::Cancel)));
}
