use super::*;
#[test]
fn actual_tray_builder_preserves_main_order_without_recovery_or_migration_commands() {
    unsafe {
        let state = State::new(None, false).unwrap();
        let (menu, _) = build_menu(&state).unwrap();
        let tree = super::super::popup_menu::contents(&state, menu.0, true)
            .unwrap()
            .tray_tree();
        assert_eq!(tree.len(), 18);
        for (i, key) in [
            (0, "tray-capture"),
            (1, "tray-live-capture"),
            (2, "record-title"),
            (3, "tray-silent-ocr"),
            (4, "tray-more"),
            (6, "tray-history"),
            (7, "tray-recent"),
            (8, "tray-favorites"),
            (10, "tray-receive"),
            (11, "tray-open-image"),
            (12, "tray-clear-pins"),
            (14, "tray-preferences"),
            (15, "tray-language"),
            (17, "tray-exit"),
        ] {
            assert_eq!(tree[i].label, crate::ui_text::text(key));
        }
        assert_eq!(tree[12].command, actions::CLEAR_PINS);
        assert!(tree[12].enabled);
        assert_eq!(tree[14].command, PREFERENCES);
        assert!(tree[14].enabled);
        assert!(tree.iter().all(|i| {
            i.command != super::super::capture_input::QUICK_SAVE
                && i.command != super::super::capture_history_ui::COMMAND
        }));
        state.click.signals.enabled.set(true);
        state.file_dialog.set(true);
        let (checked_menu, _) = build_menu(&state).unwrap();
        let checked_tree = super::super::popup_menu::contents(&state, checked_menu.0, true)
            .unwrap()
            .tray_tree();
        assert_eq!(checked_tree.len(), tree.len());
        assert!(!checked_tree[11].enabled);
        assert!(checked_tree[12].enabled);
        assert!(!checked_tree[14].enabled);
        assert!(!super::super::reference_ui::preferences_available(&state));
        state.file_dialog.set(false);
        state.exit_requested.set(true);
        assert!(!super::super::reference_ui::preferences_available(&state));
        state.exit_requested.set(false);
        assert!(super::super::reference_ui::preferences_available(&state));
        assert!(checked_tree
            .iter()
            .all(|i| i.command != crate::desktop::pin_click_through::RESTORE));
        for (index, item) in tree.iter().enumerate() {
            assert_eq!(item.separator, matches!(index, 5 | 9 | 13));
            assert_eq!(
                item.children.is_some(),
                matches!(index, 4 | 6 | 7 | 8 | 10 | 15)
            );
        }
        let more = tree[4].children.as_ref().unwrap();
        assert_eq!(
            more.iter().map(|i| i.command).collect::<Vec<_>>(),
            [
                crate::desktop::capture_input::LONG_RECORDING,
                crate::desktop::whiteboard_overlay::COMMAND,
                crate::desktop::capture_countdown::START
            ]
        );
        assert!(more[2].children.is_none());
        let receive = tree[10].children.as_ref().unwrap();
        let keys = [
            "integration-pause",
            "integration-receive",
            "integration-reject",
            "integration-automatic",
        ];
        assert_eq!(receive.len(), keys.len());
        for (item, key) in receive.iter().zip(keys) {
            assert_eq!(item.label, crate::ui_text::text(key));
            assert_eq!(item.radio, key == "integration-receive", "{key}: radio");
            assert_eq!(item.checked, key == "integration-receive", "{key}: checked");
        }
        assert!(tree[16]
            .label
            .starts_with(crate::ui_text::text("tray-autostart")));
        assert_eq!(tree[15].children.as_ref().unwrap().len(), 2);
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
