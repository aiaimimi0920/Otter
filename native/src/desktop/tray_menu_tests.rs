use super::*;
#[test]
fn actual_tray_builder_preserves_main_order_without_recovery_or_migration_commands() {
    unsafe {
        let state = State::new(None, false).unwrap();
        let (menu, _) = build_menu(&state).unwrap();
        let tree = crate::native_menu::snapshot(menu.0).unwrap();
        assert_eq!(tree.len(), 16);
        for (index, key) in [
            (0, "tray-capture"),
            (1, "tray-live-capture"),
            (2, "tray-long-capture"),
            (3, "record-title"),
            (4, "whiteboard-laser"),
            (5, "tray-delay"),
            (6, "capture-action-dock"),
            (9, "tray-receive"),
            (10, "tray-open-image"),
            (11, "export-policy-settings"),
            (13, "tray-language"),
            (15, "tray-exit"),
        ] {
            assert_eq!(tree[index].label, crate::ui_text::text(key));
        }
        assert!(tree[8]
            .label
            .starts_with(crate::ui_text::text("pin-pass-menu")));
        assert!(!tree[8].checked);
        state.click.signals.enabled.set(true);
        let (checked_menu, _) = build_menu(&state).unwrap();
        let checked_tree = crate::native_menu::snapshot(checked_menu.0).unwrap();
        assert!(checked_tree[8].checked);
        assert!(tree[7].separator && tree[12].separator);
        let section = tree[11].children.as_ref().unwrap();
        assert_eq!(section.len(), 2);
        assert_eq!(
            section[0].label,
            crate::ui_text::text("export-policy-watermark")
        );
        assert_eq!(section[1].label, crate::ui_text::text("archive-menu"));
        assert_eq!(section[0].children.as_ref().unwrap().len(), 2);
        assert_eq!(section[1].children.as_ref().unwrap().len(), 3);
        let delay = tree[5].children.as_ref().unwrap();
        assert_eq!(
            delay.iter().map(|i| i.command).collect::<Vec<_>>(),
            [
                super::super::capture_countdown::THREE,
                super::super::capture_countdown::FIVE
            ]
        );
        let receive = tree[9].children.as_ref().unwrap();
        let keys = [
            "integration-pause",
            "integration-receive",
            "integration-reject",
            "integration-automatic",
        ];
        assert_eq!(receive.len(), keys.len());
        for (item, key) in receive.iter().zip(keys) {
            assert_eq!(item.label, crate::ui_text::text(key));
            assert_eq!(item.radio && item.checked, key == "integration-receive");
        }
        assert!(tree[14]
            .label
            .starts_with(crate::ui_text::text("tray-autostart")));
        assert_eq!(tree[13].children.as_ref().unwrap().len(), 2);
    }
}
#[test]
fn cleanup_failure_retains_ownership_and_retry_removes_before_readding() {
    let installed = Cell::new(false);
    assert!(install_with(&installed, |message| message == NIM_ADD).is_err());
    assert!(installed.get());
    let mut calls = Vec::new();
    assert!(install_with(&installed, |message| {
        calls.push(message);
        false
    })
    .is_err());
    assert_eq!(calls, [NIM_DELETE]);
    assert!(installed.get());
    calls.clear();
    install_with(&installed, |message| {
        calls.push(message);
        true
    })
    .unwrap();
    assert_eq!(calls, [NIM_DELETE, NIM_ADD, NIM_SETVERSION]);
    assert!(installed.get());
}
#[test]
fn install_version_failure_removes_icon_and_add_failure_does_not_continue() {
    for fail in [Some(NIM_ADD), Some(NIM_SETVERSION), None] {
        let mut calls = Vec::new();
        let installed = Cell::new(false);
        let result = install_with(&installed, |message| {
            calls.push(message);
            Some(message) != fail
        });
        assert_eq!(result.is_ok(), fail.is_none());
        assert_eq!(installed.get(), fail.is_none());
        if fail == Some(NIM_ADD) {
            assert_eq!(calls, [NIM_ADD]);
        } else if fail.is_some() {
            assert_eq!(calls, [NIM_ADD, NIM_SETVERSION, NIM_DELETE]);
        } else {
            assert_eq!(calls, [NIM_ADD, NIM_SETVERSION]);
        }
    }
}
#[test]
fn version_four_event_rejects_other_icon_and_decodes_keyboard_activation() {
    assert_eq!(
        event(LPARAM(((ID << 16) | NIN_KEYSELECT) as isize)),
        Some(NIN_KEYSELECT)
    );
    assert_eq!(event(LPARAM(((2 << 16) | NIN_SELECT) as isize)), None);
    assert_eq!(event(LPARAM(WM_CONTEXTMENU as isize)), None);
}
