//! Owned offscreen NOACTIVATE windows verify real EDIT/menu/reentrancy/reclamation; no global input or real profiles.
use super::*;
use crate::{
    desktop::{modal_bitmap_fixture, strip_theme},
    live_relay_viewer_business::Business,
};
use serde_json::json;
use windows::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_GETSEL, EM_LINESCROLL, EM_SETSEL};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
pub(super) fn business(value: u32) -> Arc<Business> {
    Arc::new(Business::from_snapshot(&serde_json::to_vec(&json!({"session":{"observationCapabilities":["adapter"]},"observations":[{"observationId":"o","sequence":1,"state":"stable","source":"app_adapter","confidence":"high","observedAtMs":1,"value":value}]})).unwrap()).unwrap())
}
pub(super) unsafe fn create() -> (RelayWindow, Arc<ViewerSession>, Permit) {
    let (media, permit) = media();
    let window = RelayWindow::new(media.clone(), permit.clone(), 128, 96).unwrap();
    SetWindowPos(
        window.hwnd,
        None,
        -10000,
        -10000,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    )
    .unwrap();
    (window, media, permit)
}
pub(super) unsafe fn open(window: &RelayWindow) -> (HWND, HWND) {
    SendMessageW(
        window.hwnd,
        WM_SYSCOMMAND,
        Some(WPARAM(observation::OPEN)),
        Some(LPARAM(0)),
    );
    window.observation_test().unwrap()
}
pub(super) unsafe fn text(hwnd: HWND) -> String {
    let mut b = vec![0; GetWindowTextLengthW(hwnd) as usize + 1];
    let n = GetWindowTextW(hwnd, &mut b);
    String::from_utf16(&b[..n as usize]).unwrap()
}

fn records(stale: bool) -> Arc<Business> {
    let count = if stale { 1 } else { 36 };
    let rows = (0..count)
        .map(|id| {
            let mut row = json!({
                "observationId":format!("sample:{id:02}"), "sequence":1, "source":"app_adapter",
                "confidence":"high", "observedAtMs":12, "state":"stale"
            });
            if !stale {
                row["state"] = json!("stable");
                row["stableSinceMs"] = json!(10);
                row["value"] = json!("preview / section / ".repeat(12));
            }
            row
        })
        .collect::<Vec<_>>();
    let data = json!({"session":{"observationCapabilities":["adapter"]},"observations":rows});
    Arc::new(Business::from_snapshot(&serde_json::to_vec(&data).unwrap()).unwrap())
}

#[test]
fn graphite_observations_keep_the_same_readonly_selection_and_two_axis_scroll() {
    let _com = Apartment::new().unwrap();
    let _language = modal_bitmap_fixture::access_language();
    unsafe {
        let (window, media, permit) = create();
        let (panel, edit) = open(&window);
        assert!(text(edit).contains(crate::ui_text::text("integration-await-observation")));
        modal_bitmap_fixture::dialog_pair(panel, "relay-waiting");
        for (snapshot, label, name) in [
            (business(7), "integration-stable", "relay-stable"),
            (records(true), "integration-stale", "relay-stale"),
        ] {
            media.publish_business(&permit, snapshot).unwrap();
            window.refresh().unwrap();
            assert!(text(edit).contains(crate::ui_text::text(label)));
            modal_bitmap_fixture::dialog_pair(panel, name);
        }
        media.publish_business(&permit, records(false)).unwrap();
        window.refresh().unwrap();
        let document = text(edit);
        assert!(document.contains("sample:35"));
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(2)), Some(LPARAM(7)));
        SendMessageW(edit, EM_LINESCROLL, Some(WPARAM(6)), Some(LPARAM(4)));
        let position = || {
            (
                GetScrollPos(edit, SB_HORZ),
                SendMessageW(edit, EM_GETFIRSTVISIBLELINE, None, None).0,
            )
        };
        let before = position();
        assert!(before.0 > 0 && before.1 > 0, "{before:?}");
        modal_bitmap_fixture::dialog_pair(panel, "relay-scrolled");
        assert_eq!(window.observation_test(), Some((panel, edit)));
        assert_eq!(position(), before);
        assert_eq!(text(edit), document);
        let selection = SendMessageW(edit, EM_GETSEL, None, None).0 as usize;
        assert_eq!((selection & 0xffff, selection >> 16), (2, 7));
        let required = WS_VSCROLL.0 | WS_HSCROLL.0 | (ES_READONLY | ES_MULTILINE) as u32;
        assert_eq!(
            GetWindowLongPtrW(edit, GWL_STYLE) as u32 & required,
            required
        );
        let mut affinity = 0;
        GetWindowDisplayAffinity(panel, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        window.close().unwrap();
        assert!(!strip_theme::modeless::tracks(panel));
        assert!(!IsWindow(Some(edit)).as_bool());
    }
}
#[test]
fn explicit_menu_reuses_one_readonly_capture_excluded_window_and_preserves_selection_on_heartbeats()
{
    let _com = Apartment::new().unwrap();
    unsafe {
        let (window, media, permit) = create();
        let b = business(7);
        media.publish_business(&permit, b.clone()).unwrap();
        window.refresh().unwrap();
        assert!(window.observation_test().is_none());
        let (panel, edit) = open(&window);
        assert_ne!(GetForegroundWindow(), panel);
        assert_eq!(
            GetWindowLongPtrW(edit, GWL_STYLE) as u32 & ES_READONLY as u32,
            ES_READONLY as u32
        );
        assert!(text(edit).contains(&crate::ui_text::format(
            "integration-observation-value",
            &[("value", "7".into())]
        )));
        assert_eq!(open(&window), (panel, edit));
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(2)), Some(LPARAM(7)));
        // Ordinary media/input/state notices must not rewrite EDIT or clear user selections even if they publish a new Business Arc.
        media
            .publish_business(&permit, Arc::new(b.as_ref().clone()))
            .unwrap();
        window.refresh().unwrap();
        let selection = SendMessageW(edit, EM_GETSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as usize;
        assert_eq!((selection & 0xffff, selection >> 16), (2, 7));
        media.publish_business(&permit, business(9)).unwrap();
        window.refresh().unwrap();
        let selection = SendMessageW(edit, EM_GETSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as usize;
        assert_eq!((selection & 0xffff, selection >> 16), (2, 7));
        assert!(text(edit).contains(&crate::ui_text::format(
            "integration-observation-value",
            &[("value", "9".into())]
        )));
        assert!(!text(edit).contains(&crate::ui_text::format(
            "integration-observation-value",
            &[("value", "7".into())]
        )));
        let mut affinity = 0;
        GetWindowDisplayAffinity(panel, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        window.close().unwrap();
        assert!(!IsWindow(Some(panel)).as_bool());
        assert!(!IsWindow(Some(edit)).as_bool());
        assert!(media.validate(&permit).is_ok());
    }
}
#[test]
fn closing_inspector_keeps_media_but_revocation_closes_reopened_inspector_and_drops_snapshot() {
    let _com = Apartment::new().unwrap();
    unsafe {
        let (window, media, permit) = create();
        let b = business(7);
        let weak = Arc::downgrade(&b);
        media.publish_business(&permit, b).unwrap();
        window.refresh().unwrap();
        let (panel, _) = open(&window);
        SendMessageW(panel, WM_CLOSE, Some(WPARAM(0)), Some(LPARAM(0)));
        window.refresh().unwrap();
        assert!(window.is_alive());
        assert!(window.observation_test().is_none());
        assert!(media.validate(&permit).is_ok());
        let (panel, edit) = open(&window);
        media.close();
        window.refresh().unwrap();
        assert!(!window.is_alive());
        assert!(!IsWindow(Some(panel)).as_bool());
        assert!(!IsWindow(Some(edit)).as_bool());
        assert!(weak.upgrade().is_none());
    }
}
pub(super) unsafe extern "system" fn close_parent(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    parent: usize,
) -> LRESULT {
    let result = DefSubclassProc(hwnd, message, wp, lp);
    if message == WM_SETTEXT {
        let _ = DestroyWindow(HWND(parent as *mut _));
    }
    result
}
#[test]
fn reentrant_parent_close_during_edit_update_never_restores_inspector_or_borrowed_snapshot() {
    let _com = Apartment::new().unwrap();
    unsafe {
        let (window, media, permit) = create();
        media.publish_business(&permit, business(1)).unwrap();
        window.refresh().unwrap();
        let (panel, edit) = open(&window);
        assert!(SetWindowSubclass(edit, Some(close_parent), 1, window.hwnd.0 as usize).as_bool());
        media.publish_business(&permit, business(2)).unwrap();
        window.refresh().unwrap();
        assert!(!window.is_alive());
        assert!(window.state.observation.borrow().is_none());
        assert!(!IsWindow(Some(panel)).as_bool());
        assert!(!IsWindow(Some(edit)).as_bool());
    }
}
