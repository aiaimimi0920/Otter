use super::*;
#[test]
fn loom_compute_submenu_requires_a_managed_device_and_separate_grants() {
    crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        let state = State::new(None, false).unwrap();
        let scope = std::sync::Arc::new(crate::loom_compute::consent::Scope {
            origin: "https://loom.example".into(),
            loom_id: format!("loom-{}", "a".repeat(64)),
            device_id: "device:one".into(),
        });
        {
            let mut view = state.authorization.borrow_mut();
            view.connected = true;
            view.origin = Some(scope.origin.clone());
            view.loom_id = Some(scope.loom_id.clone());
        }
        let commands = || {
            let (menu, _) = build_menu(&state).unwrap();
            super::super::popup_menu::contents(&state, menu.0, true)
                .unwrap()
                .tray_tree()
                .into_iter()
                .find(|i| i.label == crate::ui_text::text("integration-compute"))
                .and_then(|item| item.children)
                .unwrap_or_default()
                .into_iter()
                .filter(|i| {
                    i.enabled && super::super::device_authorization_ui::compute::handles(i.command)
                })
                .map(|i| i.label)
                .collect::<Vec<_>>()
        };
        assert!(commands().is_empty());
        state.authorization.borrow_mut().compute.scope = Some(scope);
        assert_eq!(
            commands(),
            [crate::ui_text::text("integration-compute-grant")]
        );
        state.authorization.borrow_mut().compute.projects = Some("C:/Projects".into());
        assert_eq!(
            commands(),
            [
                crate::ui_text::text("integration-compute-herdr"),
                crate::ui_text::text("integration-compute-revoke")
            ]
        );
        state.authorization.borrow_mut().compute.projects =
            Some(format!("C:/{}leaf", "build&work/".repeat(420)).into());
        state.authorization.borrow_mut().connected = false;
        assert_eq!(
            commands(),
            [crate::ui_text::text("integration-compute-revoke")]
        );
    });
}
#[test]
fn actual_tray_builder_preserves_main_order_without_recovery_or_migration_commands() {
    crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
        crate::ui_text::set_language(crate::ui_text::DisplayLanguage::SimplifiedChinese);
        let state = State::new(None, false).unwrap();
        let (menu, _) = build_menu(&state).unwrap();
        let tree = super::super::popup_menu::contents(&state, menu.0, true)
            .unwrap()
            .tray_tree();
        assert_eq!(tree.len(), 20);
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
            (13, "tray-groups-menu"),
            (15, "tray-hide-desktop-icons"),
            (16, "tray-preferences"),
            (17, "tray-language"),
            (19, "tray-exit"),
        ] {
            assert_eq!(tree[i].label, crate::ui_text::text(key));
        }
        assert_eq!(tree[12].command, actions::CLEAR_PINS);
        assert!(tree[12].enabled);
        assert_eq!(tree[15].command, HIDE_DESKTOP_ICONS);
        assert!(tree[15].enabled);
        assert_eq!(tree[16].command, PREFERENCES);
        assert!(tree[16].enabled);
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
        assert!(!checked_tree[16].enabled);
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
            assert_eq!(item.separator, matches!(index, 5 | 9 | 14));
            assert_eq!(
                item.children.is_some(),
                matches!(index, 4 | 6 | 7 | 8 | 10 | 13 | 17)
            );
        }
        let more = tree[4].children.as_ref().unwrap();
        assert_eq!(
            more.iter().map(|i| i.command).collect::<Vec<_>>(),
            [
                crate::desktop::capture_input::LONG_RECORDING,
                crate::desktop::capture_input::TUTORIAL,
                crate::desktop::whiteboard_overlay::COMMAND,
                crate::desktop::capture_countdown::START
            ]
        );
        assert!(more[3].children.is_none());
        let receive = tree[10].children.as_ref().unwrap();
        assert_eq!(more[3].label, crate::ui_text::text("tray-delay"));
        let keys = [
            "tray-policy-pause",
            "tray-policy-auto",
            "tray-policy-ask",
            "tray-policy-reject",
        ];
        assert_eq!(receive.len(), keys.len());
        for (item, key) in receive.iter().zip(keys) {
            assert_eq!(item.label, crate::ui_text::text(key));
            assert_eq!(item.radio, key == "tray-policy-ask", "{key}: radio");
            assert_eq!(item.checked, key == "tray-policy-ask", "{key}: checked");
        }
        assert!(tree[18]
            .label
            .starts_with(crate::ui_text::text("tray-autostart")));
        let languages = tree[17].children.as_ref().unwrap();
        assert_eq!(languages.len(), 2);
        assert_eq!(languages.iter().filter(|i| i.checked).count(), 1);
        for item in tree.iter().chain(more).chain(receive).chain(languages) {
            assert_eq!(item.label.trim_start(), item.label);
        }
        if std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR").is_some() {
            use crate::desktop::strip_theme::samples;
            let owner = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("tray test"),
                WS_OVERLAPPED,
                0,
                0,
                100,
                100,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let mut children = super::super::popup_menu::contents(&state, menu.0, true)
                .unwrap()
                .tray_tree();
            samples::menu(owner, "receive", children[10].children.take().unwrap());
            samples::menu(owner, "tray", tree);
            DestroyWindow(owner).unwrap();
        }
    });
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
#[test]
fn tray_groups_entry_anchors_tabbed_groups_flyout_when_groups_exist() {
    use crate::workspace::Group;
    use crate::workspace_id::UnitId;
    unsafe {
        let state = State::new(None, false).unwrap();
        *state.group_catalog.borrow_mut() = vec![Group {
            id: UnitId::parse("tray-g1").unwrap(),
            name: "工作流".into(),
            hidden: false,
            locked: false,
        }];
        let (menu, _) = build_menu(&state).unwrap();
        let tree = super::super::popup_menu::contents(&state, menu.0, true)
            .unwrap()
            .tray_tree();
        let groups_sub = tree
            .iter()
            .find(|item| item.label == crate::ui_text::text("tray-groups-menu"))
            .and_then(|item| item.children.as_ref())
            .unwrap();
        assert_eq!(groups_sub.len(), 1);
        assert_eq!(
            groups_sub[0].command,
            super::super::tray_library_flyout::GROUPS_CMD
        );
    }
}
