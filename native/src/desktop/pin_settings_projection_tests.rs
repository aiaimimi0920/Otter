//! Inline screenshot rows and the original request lifecycle: tabs neither enqueue networking nor cancel; invalid sources/disabled buttons cannot commit.
use super::*;
use crate::desktop::device_authorization_ui::{self as auth, Request};
use crate::ui_text::{self, DisplayLanguage};
pub(super) struct LanguageReset(pub DisplayLanguage);
impl Drop for LanguageReset {
    fn drop(&mut self) {
        ui_text::set_language(self.0);
    }
}
pub(super) unsafe fn caption(hwnd: HWND) -> String {
    let mut text = [0u16; 512];
    let length = GetWindowTextW(hwnd, &mut text) as usize;
    String::from_utf16_lossy(&text[..length])
}
pub(super) unsafe fn tooltip(panel: HWND, child: HWND) -> String {
    use windows::Win32::{System::Threading::GetCurrentThreadId, UI::Controls::*};
    let mut target = (panel, Vec::<HWND>::new());
    unsafe extern "system" fn find(hwnd: HWND, data: LPARAM) -> windows::core::BOOL {
        let target = &mut *(data.0 as *mut (HWND, Vec<HWND>));
        let mut class = [0u16; 32];
        let length = GetClassNameW(hwnd, &mut class) as usize;
        if GetWindow(hwnd, GW_OWNER).ok() == Some(target.0)
            && String::from_utf16_lossy(&class[..length]) == "tooltips_class32"
        {
            target.1.push(hwnd);
        }
        true.into()
    }
    assert!(EnumThreadWindows(
        GetCurrentThreadId(),
        Some(find),
        LPARAM(&mut target as *mut _ as isize),
    )
    .as_bool());
    // The inline opacity lock and the property toolkit own separate tooltips.
    // Match the exact HWND registered as a tool rather than window order.
    let mut matching = target.1.into_iter().filter(|&hwnd| {
        let mut info = TTTOOLINFOW {
            cbSize: std::mem::offset_of!(TTTOOLINFOW, lpReserved) as u32,
            hwnd: panel,
            uId: child.0 as usize,
            ..Default::default()
        };
        SendMessageW(
            hwnd,
            TTM_GETTOOLINFOW,
            None,
            Some(LPARAM(&mut info as *mut _ as isize)),
        )
        .0 != 0
    });
    let tooltip = matching.next().expect("tooltip not registered for child");
    assert!(
        matching.next().is_none(),
        "multiple tooltip owners for child"
    );
    let mut text = [0u16; 512];
    let mut info = TTTOOLINFOW {
        cbSize: std::mem::offset_of!(TTTOOLINFOW, lpReserved) as u32,
        hwnd: panel,
        uId: child.0 as usize,
        lpszText: windows::core::PWSTR(text.as_mut_ptr()),
        ..Default::default()
    };
    SendMessageW(
        tooltip,
        TTM_GETTEXTW,
        Some(WPARAM(text.len())),
        Some(LPARAM(&mut info as *mut _ as isize)),
    );
    let length = text.iter().position(|c| *c == 0).unwrap();
    String::from_utf16_lossy(&text[..length])
}
unsafe fn rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    GetWindowRect(hwnd, &mut rect).unwrap();
    rect
}
#[test]
fn snapshot_is_per_pin_and_switching_mode_sends_nothing() {
    unsafe {
        let f = Fixture::new();
        let panel = open(&f);
        assert!(IsWindowEnabled(field(panel, 212)).as_bool());
        SendMessageW(field(panel, 212), BM_CLICK, None, None);
        dispatch(&f);
        assert!(settings::snapshot_mode(&f.state));
        assert!(f.state.authorization.borrow().request.is_none());
        let other = Fixture::new();
        assert!(!settings::snapshot_mode(&other.state));
        for id in [203, 206, 202] {
            SendMessageW(field(panel, id), BM_CLICK, None, None);
            dispatch(&f);
        }
        assert!(settings::snapshot_mode(&f.state));
        assert!(f.state.wants_automatic_return());
        assert!(!other.state.wants_automatic_return());
        assert!(auth::editing::requested_mode(&f.state).is_none());
        assert!(f.state.authorization.borrow().request.is_none());
        SendMessageW(field(panel, 205), BM_CLICK, None, None);
        dispatch(&f);
        assert!(!settings::snapshot_mode(&f.state));
        assert!(f.state.authorization.borrow().request.is_none());
    }
}
#[test]
fn confirmed_snapshot_queues_only_fixed_targets_and_rejects_later_pixel_swap() {
    use crate::projection_delivery::targets::Directory;
    unsafe {
        let f = Fixture::new();
        let panel = open(&f);
        SendMessageW(field(panel, 212), BM_CLICK, None, None);
        dispatch(&f);
        let s = &f.state;
        let origin = "https://loom.example";
        let catalog = |ids: &[&str]| {
            Directory::parse(&serde_json::to_vec(&serde_json::json!({
            "targets":ids.iter().map(|id| serde_json::json!({"deviceId":id,"name":"Same name",
                "policy":"confirm","route":"shared_loom"})).collect::<Vec<_>>(),
            "groups":[], "peerDirectory":{"status":"complete"},"friends":{"users":[]}
        })).unwrap(), origin).unwrap().into()
        };
        {
            let mut view = s.authorization.borrow_mut();
            view.origin = Some(origin.into());
            view.connected = true;
            view.sender.ready = true;
            view.targets.directory = Some(catalog(&["target-1", "target-2", "target-3"]));
        }
        let mut pending = settings::ConfirmedTargets::all(f.owner.0, s);
        assert!(s.authorization.borrow().request.is_none());
        s.authorization.borrow_mut().targets.directory =
            Some(catalog(&["target-4", "target-2", "target-3", "target-1"]));
        for expected in ["target-1", "target-2"] {
            assert!(pending.poll(f.owner.0, s));
            let Some(Request::SendSnapshot(t)) = s.authorization.borrow_mut().request.take() else {
                panic!("snapshot not queued")
            };
            assert_eq!(t.target.directory.targets()[t.target.index].id(), expected);
            assert!(t.consent.text.is_none() && t.consent.matches(s));
        }
        s.canvas.borrow_mut().image.as_mut().unwrap().pixels = vec![33; 64 * 64 * 4].into();
        pending.poll(f.owner.0, s);
        assert!(s.authorization.borrow().request.is_none());
    }
}
#[test]
fn inline_tabs_keep_compact_rows_and_inflight_request_while_switching() {
    let _reset = LanguageReset(ui_text::current_language());
    for language in DisplayLanguage::ALL {
        ui_text::set_language(language);
        unsafe {
            let f = Fixture::new();
            let panel = open(&f);
            let width = field(panel, settings::WIDTH);
            let controls: Vec<_> = [201, 202, 203, 212, 205, 206, 217, 218, 208, 209, 222, 223]
                .into_iter()
                .map(|id| (id, field(panel, id)))
                .collect();
            for display in DisplayLanguage::ALL {
                ui_text::set_language(display);
                settings::refresh(&f.state);
                for &(id, hwnd) in &controls {
                    assert_eq!(field(panel, id), hwnd);
                }
                for (id, key) in [
                    (201, "pin-connect"),
                    (202, "pin-send"),
                    (203, "pin-receive"),
                    (222, "pin-qr-out"),
                    (223, "pin-link-out"),
                ] {
                    let expected = ui_text::text(key);
                    assert_eq!(caption(field(panel, id)), expected);
                    assert_eq!(tooltip(panel, field(panel, id)), expected);
                }
                assert_eq!(rect(field(panel, 202)).top, rect(field(panel, 203)).top);
                let viewport = GetParent(field(panel, 217)).unwrap();
                assert!(GetDlgItem(Some(viewport), 230 * 4).is_err());
                assert_eq!(
                    settings::frame::status_well_value(viewport, 217).as_deref(),
                    Some(ui_text::text("pin-disconnected"))
                );
                for ids in [
                    &[212, 205, 206, 222, 223][..],
                    &[208, 209, 218],
                    &[217, 201],
                ] {
                    let top = rect(field(panel, ids[0])).top;
                    assert!(
                        ids.iter().all(|id| rect(field(panel, *id)).top == top),
                        "{display:?}: {ids:?}"
                    );
                }
            }
            ui_text::set_language(language);
            settings::refresh(&f.state);
            assert!(IsWindowEnabled(field(panel, 218)).as_bool());
            for id in [222, 223] {
                assert!(!IsWindowEnabled(field(panel, id)).as_bool());
            }
            f.state.authorization.borrow_mut().request = Some(Request::ProjectionTargets);
            settings::refresh(&f.state);
            let slots = [212, 205, 206, 222, 223].map(|id| rect(field(panel, id)));
            let bottom = rect(field(panel, 218)).bottom;
            let frame = rect(panel);
            for id in [203, 202, 203] {
                SendMessageW(field(panel, id), BM_CLICK, None, None);
                dispatch(&f);
                assert!(matches!(
                    f.state.authorization.borrow().request,
                    Some(Request::ProjectionTargets)
                ));
                assert_eq!(field(panel, settings::WIDTH), width);
                assert_eq!(rect(panel), frame);
            }
            for row in [
                &[217, 201][..],
                &[202, 203],
                &[205, 206, 207, 222, 223],
                &[219, 210, 211],
            ] {
                let top = rect(field(panel, row[0])).top;
                for &id in row {
                    assert!(IsWindowVisible(field(panel, id)).as_bool());
                    assert_eq!(rect(field(panel, id)).top, top, "{language:?}: {row:?}");
                }
            }
            assert_eq!(
                slots,
                [205, 206, 207, 222, 223].map(|id| rect(field(panel, id)))
            );
            for (i, id) in [(3, 210), (4, 211)] {
                let lower = rect(field(panel, id));
                assert_eq!(
                    (lower.left, lower.right, lower.bottom),
                    (slots[i].left, slots[i].right, bottom)
                );
            }
            for (id, key) in [
                (205, "pin-receive-one-way"),
                (206, "pin-receive-two-way"),
                (207, "pin-policy-confirm"),
                (222, "pin-qr-in"),
                (223, "pin-link-in"),
            ] {
                assert_eq!(tooltip(panel, field(panel, id)), ui_text::text(key));
            }
            assert!(IsWindowEnabled(field(panel, 205)).as_bool());
            assert!(IsWindowEnabled(field(panel, 206)).as_bool());
            assert!(!IsWindowEnabled(field(panel, 207)).as_bool());
            assert!(!IsWindowEnabled(field(panel, 210)).as_bool());
            assert!(!IsWindowEnabled(field(panel, 211)).as_bool());
            assert!(f.state.error.borrow().is_none());
        }
    }
}
#[test]
fn viewport_status_tracks_loom_receipts_and_receiver_without_reflow() {
    use crate::projection_delivery::sender::binding::{tests as saved, Binding};
    unsafe {
        let f = Fixture::new();
        let s = &f.state;
        let panel = open(&f);
        let viewport = GetParent(field(panel, 217)).unwrap();
        let refresh_mask = || {
            settings::refresh(s);
            assert!(settings::is_open(s));
            // WM_DRAWITEM must be able to read while the owner is borrowed.
            let _session = s.pin_settings.borrow_mut();
            let _authorization = s.authorization.borrow_mut();
            settings::frame::status_mask(viewport)
        };
        let widths = || {
            [208, 209, 218, 222, 223].map(|id| {
                let r = rect(field(panel, id));
                r.right - r.left
            })
        };
        let origin = "https://loom.example";
        assert_eq!(refresh_mask(), 0);
        s.authorization.borrow_mut().request = Some(Request::Select(origin.into()));
        assert_eq!(refresh_mask(), 1);
        {
            let mut view = s.authorization.borrow_mut();
            view.request = None;
            view.origin = Some(origin.into());
            view.connected = true;
            view.loom_name = "Test Loom".into();
        }
        assert_eq!(refresh_mask(), 2);
        let before = widths();
        {
            let mut view = s.authorization.borrow_mut();
            view.editing.recovery = true;
            view.sender.retry = Some(s.unit_id.clone());
            view.sender.cancelable = true;
        }
        let scope = "a".repeat(64);
        let unit = s.unit_id.as_str();
        let source = saved::source(unit, &scope);
        let (_directory, _store, intent) = saved::signed(unit, &scope, origin);
        for linked in [false, true] {
            let response = saved::response(&intent, 1, intent.digest(), linked);
            let candidate = Binding::prepare(
                &source,
                &intent,
                &response,
                "Target",
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap();
            assert_eq!(candidate.binding().linked(), linked);
            s.authorization.borrow_mut().sender.bindings = vec![candidate.binding().clone()];
            assert_eq!(refresh_mask(), if linked { 2 } else { 6 });
            assert_eq!(widths(), before);
            let value = settings::frame::status_well_value(viewport, 217).unwrap();
            assert_eq!(value, format!("{}/1 · Test Loom", usize::from(linked)));
            let ids = [
                91, 92, 93, 104, 105, 112, 113, 107, 106, 114, 115, 101, 102, 103, 108, 109, 110,
                217, 201, 224, 227, 228, 202, 203, 212, 205, 206, 222, 223, 208, 209, 218,
            ];
            assert_eq!(ids.len(), 32);
            for id in ids {
                assert!(IsWindowVisible(field(panel, id)).as_bool(), "missing {id}");
            }
        }
        SendMessageW(field(panel, 203), BM_CLICK, None, None);
        dispatch(&f);
        assert_eq!(refresh_mask(), 10);
        let (_, binding) = crate::projection_account::tests::scene_tests::fixture(
            serde_json::from_value(serde_json::json!(scope)).unwrap(),
            unit,
        );
        s.authorization.borrow_mut().origin = Some(binding.origin().into());
        s.authorization.borrow_mut().account.bindings = vec![binding.clone()];
        assert_eq!(refresh_mask(), 26);
        assert!(IsWindowEnabled(field(panel, 210)).as_bool());
        s.authorization.borrow_mut().account.bindings = vec![binding.stop()];
        assert_eq!(refresh_mask(), 10);
        assert!(!IsWindowEnabled(field(panel, 210)).as_bool());
    }
}

struct CaptionHook {
    owner: HWND,
    state: *const crate::desktop::State,
    mode: u8,
    fired: std::cell::Cell<bool>,
}
unsafe extern "system" fn caption_hook(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let hook = &*(data as *const CaptionHook);
    if message == WM_SETTEXT && !hook.fired.replace(true) {
        match hook.mode {
            0 => {
                SendMessageW(hook.owner, WM_NULL, None, None);
            }
            1 => return LRESULT(0),
            _ => settings::close(&*hook.state),
        }
    }
    windows::Win32::UI::Shell::DefSubclassProc(hwnd, message, wp, lp)
}
#[test]
fn caption_refresh_reentry_and_failed_writes_preserve_panel_and_numeric_drafts() {
    use windows::Win32::UI::Shell::{RemoveWindowSubclass, SetWindowSubclass};
    let _reset = LanguageReset(ui_text::current_language());
    ui_text::set_language(DisplayLanguage::English);
    unsafe {
        let f = Fixture::new();
        let panel = open(&f);
        let connect = field(panel, 201);
        let width = field(panel, settings::WIDTH);
        SetWindowTextW(width, windows::core::w!("456")).unwrap();
        for (mode, language) in [
            (0, DisplayLanguage::SimplifiedChinese),
            (1, DisplayLanguage::English),
            (2, DisplayLanguage::SimplifiedChinese),
        ] {
            let hook = CaptionHook {
                owner: f.owner.0,
                state: &*f.state,
                mode,
                fired: std::cell::Cell::new(false),
            };
            SetWindowSubclass(connect, Some(caption_hook), 1, &hook as *const _ as usize)
                .ok()
                .unwrap();
            ui_text::set_language(language);
            settings::refresh(&f.state);
            assert!(hook.fired.get());
            RemoveWindowSubclass(connect, Some(caption_hook), 1)
                .ok()
                .unwrap();
            assert_eq!(field(panel, settings::WIDTH), width);
            assert_eq!(caption(width), "456");
            if mode == 2 {
                assert!(!settings::is_open(&f.state));
                assert!(!IsWindowVisible(panel).as_bool());
            } else {
                assert!(settings::is_open(&f.state));
                assert!(IsWindowVisible(panel).as_bool());
                // A failed write is not cached as success; the next refresh retries it.
                if mode == 1 {
                    settings::refresh(&f.state);
                }
                assert_eq!(field(panel, 201), connect);
                assert_eq!(caption(connect), ui_text::text("pin-connect"));
                assert_eq!(caption(field(panel, 203)), ui_text::text("pin-receive"));
            }
        }
    }
}
#[test]
fn old_tab_notification_cannot_apply_after_origin_changes() {
    unsafe {
        let f = Fixture::new();
        let panel = open(&f);
        SendMessageW(field(panel, 203), BM_CLICK, None, None);
        f.state.authorization.borrow_mut().origin = Some("https://other.example".into());
        dispatch(&f);
        // A rejected stale message must not switch to the receiving page; device buttons remain.
        assert!(IsWindowVisible(field(panel, 208)).as_bool());
        assert!(f.state.authorization.borrow().request.is_none());
    }
}
#[test]
fn projection_inline_icons_use_supported_baseline_geometry() {
    for svg in [
        include_str!("../../assets/edit-strip/SettingsOneWay.svg"),
        include_str!("../../assets/edit-strip/SettingsOneWayReceive.svg"),
        include_str!("../../assets/edit-strip/SettingsTwoWay.svg"),
        include_str!("../../assets/edit-strip/SettingsImport.svg"),
        include_str!("../../assets/edit-strip/SettingsExport.svg"),
        include_str!("../../assets/edit-strip/SettingsQr.svg"),
        include_str!("../../assets/edit-strip/SettingsLink.svg"),
        include_str!("../../assets/edit-strip/SettingsSource.svg"),
        include_str!("../../assets/edit-strip/SettingsCopy.svg"),
        include_str!("../../assets/edit-strip/SettingsUnlink.svg"),
        include_str!("../../assets/edit-strip/SettingsDevices.svg"),
        include_str!("../../assets/edit-strip/SettingsGroups.svg"),
        include_str!("../../assets/edit-strip/SettingsFriends.svg"),
    ] {
        neuro_mini_ui::Icon::svg(svg).validate().unwrap();
    }
}
#[test]
fn device_and_group_buttons_filter_only_commands_not_the_shared_sender_owner() {
    unsafe {
        let f = Fixture::new();
        open(&f);
        f.state.authorization.borrow_mut().origin = Some("https://loom.example".into());
        f.state.authorization.borrow_mut().targets.directory = Some(std::sync::Arc::new(
            crate::projection_delivery::targets::Directory::parse(
                &serde_json::to_vec(&crate::projection_delivery::targets::tests::body()).unwrap(),
                "https://loom.example",
            )
            .unwrap(),
        ));
        let devices = auth::settings::items(auth::settings::Section::Devices, &f.state).unwrap();
        assert!(devices.iter().any(|i| i.command == auth::sender::BASE));
        let groups = auth::settings::items(auth::settings::Section::Groups, &f.state).unwrap();
        assert!(!groups.iter().any(|i| i.command == auth::sender::BASE));
        assert!(groups.iter().any(|i| i.command == auth::targets::REFRESH));
        assert!(f.state.authorization.borrow().request.is_none());
    }
}

#[test]
fn two_way_can_be_selected_before_projection_and_survives_sidebar_reopen() {
    unsafe {
        let f = Fixture::new();
        let panel = open(&f);
        assert!(IsWindowEnabled(field(panel, 206)).as_bool());
        SendMessageW(field(panel, 206), BM_CLICK, None, None);
        dispatch(&f);
        assert_eq!(
            auth::editing::mode(&f.state),
            crate::projection_edit::Mode::TwoWay
        );
        assert!(f.state.projection_edit.borrow().is_none());
        assert!(f.state.authorization.borrow().request.is_none());
        settings::close(&f.state);
        settings::toggle(f.owner.0, &f.state).unwrap();
        assert_eq!(
            auth::editing::mode(&f.state),
            crate::projection_edit::Mode::TwoWay
        );
        SendMessageW(field(panel, 205), BM_CLICK, None, None);
        dispatch(&f);
        assert_eq!(
            auth::editing::mode(&f.state),
            crate::projection_edit::Mode::OneWay
        );
    }
}
