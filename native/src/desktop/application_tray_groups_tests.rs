use super::*;

#[test]
fn tray_group_flyout_includes_ungrouped_applies_multi_selection_renames_and_deletes() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let instance = crate::desktop::workspace_window_fixture::register();
        let resident =
            DocumentWindow::create(instance, State::new(None, false).unwrap(), false).unwrap();
        let mut app = Application::new(instance, resident);
        app.ensure_tray_with(|doc| {
            tray::start_with(&doc.state, || {
                doc.state.tray.recovery.set(true);
                Ok(())
            })
        });

        let image = crate::desktop::image::Image::from_encoded(
            crate::desktop::application::smoke::image_fixture::PNG,
        )
        .unwrap();
        for _ in 0..3 {
            app.add_state(State::new(Some(image.clone()), true).unwrap(), false)
                .unwrap();
        }
        for i in 2..=3 {
            app.documents[i].show_content(SW_SHOWNOACTIVATE);
        }
        let p1 = app.documents[1].state.unit_id.clone();
        let p2 = app.documents[2].state.unit_id.clone();
        let p3 = app.documents[3].state.unit_id.clone();
        app.create_group_for(std::slice::from_ref(&p1), "设计参考".into(), false)
            .unwrap();
        app.create_group_for(std::slice::from_ref(&p2), "竞品对比".into(), false)
            .unwrap();
        // A restored hidden pin has never been shown or sent to the tray in this process.
        let first = app.workspace.group_of(&p1).unwrap().id.clone();
        app.workspace.set_group_visibility(|id| *id != first);
        app.sync_groups();
        let doc = &app.documents[1];
        doc.show_content(SW_SHOWNOACTIVATE);
        assert!(!IsWindowVisible(doc.window.0).as_bool());
        app.show_all_groups(false).unwrap();
        assert!(IsWindowVisible(app.documents[1].window.0).as_bool());
        assert!(!tray::is_hidden(&app.documents[1].state));

        let flag = Cell::new(true);
        let mut thumbs = HashMap::new();
        let GroupOutcome::Refresh {
            snapshot: snap,
            sync_preview,
        } = app.step_group_flyout(&flag, &mut thumbs, None)
        else {
            panic!("expected initial snapshot");
        };
        assert!(sync_preview);
        assert_eq!(snap.groups.len(), 3);
        assert_eq!(snap.groups[0].id, GroupFilterId::Ungrouped);
        assert_eq!(snap.groups[0].count, 1);
        assert!(snap.desktop_active.is_empty());
        assert_eq!(snap.pins.len(), 3);
        let g1_id = snap.groups[1].id.custom_id().unwrap().clone();
        let g2_id = snap.groups[2].id.custom_id().unwrap().clone();
        let g1 = GroupFilterId::Group(g1_id.clone());
        let g2 = GroupFilterId::Group(g2_id.clone());

        let mut session = GroupSession::default();
        let original = app.workspace.group_stamp();
        let GroupOutcome::Refresh { snapshot, .. } = session.step(
            &mut app,
            &flag,
            Some(GroupAction::DeleteGroup(g1_id.clone())),
        ) else {
            panic!()
        };
        assert_eq!(snapshot.deleted.as_deref(), Some("设计参考"));
        assert_eq!(snapshot.groups[0].count, 2);
        assert!(snapshot
            .pins
            .iter()
            .find(|p| p.unit_id == p1)
            .unwrap()
            .group_id
            .is_none());
        let GroupOutcome::Refresh { snapshot, .. } =
            session.step(&mut app, &flag, Some(GroupAction::UndoDelete))
        else {
            panic!()
        };
        assert_eq!(snapshot.groups[1].id, g1);
        session.finish(&mut app).unwrap();
        assert!(original.matches(&app.workspace));
        // p1 hides first, but p2 cannot be hidden. Neither filter nor HWNDs may change.
        app.documents[2].state.file_dialog.set(true);
        app.apply_visible_groups(&[GroupFilterId::Ungrouped]);
        assert!(app.current_visible_group_ids().is_empty());
        assert!(app.workspace.groups().iter().all(|g| !g.hidden));
        assert!(app.switch_hidden_ungrouped.is_empty());
        for doc in &app.documents[1..] {
            assert!(!tray::is_hidden(&doc.state));
            assert!(IsWindowVisible(doc.window.0).as_bool());
        }
        app.documents[2].state.file_dialog.set(false);
        // An independent tray hide is not owned by the filter, even when its group cycles.
        let doc = &app.documents[1];
        tray::hide_with(doc.window.0, &doc.state, || Ok(())).unwrap();
        app.apply_visible_groups(&[GroupFilterId::Ungrouped]);
        app.documents[1].show_content(SW_SHOWNOACTIVATE);
        app.show_all_groups(false).unwrap();
        let doc = &app.documents[1];
        assert!(tray::is_hidden(&doc.state));
        assert!(!IsWindowVisible(doc.window.0).as_bool());
        tray::restore_window_noactivate(doc.window.0, &doc.state);
        // Applying ONLY "未分组" hides p1 + p2 and keeps ungrouped p3 visible on desktop.
        let GroupOutcome::Refresh {
            snapshot: ungrouped_only,
            ..
        } = app.step_group_flyout(
            &flag,
            &mut thumbs,
            Some(GroupAction::ApplyVisibleGroups(vec![
                GroupFilterId::Ungrouped,
            ])),
        )
        else {
            panic!("expected ungrouped-only refresh");
        };
        assert_eq!(
            ungrouped_only.desktop_active,
            vec![GroupFilterId::Ungrouped]
        );
        assert!(!IsWindowVisible(app.documents[1].window.0).as_bool());
        assert!(!IsWindowVisible(app.documents[2].window.0).as_bool());
        assert!(IsWindowVisible(app.documents[3].window.0).as_bool());

        // Applying g1 + g2 simultaneously shows p1 + p2 and hides ungrouped p3.
        let GroupOutcome::Refresh {
            snapshot: multi,
            sync_preview,
        } = app.step_group_flyout(
            &flag,
            &mut thumbs,
            Some(GroupAction::ApplyVisibleGroups(vec![
                g1.clone(),
                g2.clone(),
            ])),
        )
        else {
            panic!("expected multi-group refresh");
        };
        assert!(sync_preview);
        assert!(flag.get());
        assert_eq!(multi.desktop_active, vec![g1.clone(), g2.clone()]);
        app.documents[1].state.file_dialog.set(true);
        assert!(app.delete_group(&g1_id).is_err());
        assert_eq!(app.workspace.group_of(&p1).unwrap().id, g1_id);
        assert_eq!(app.current_visible_group_ids(), multi.desktop_active);
        app.documents[1].state.file_dialog.set(false);
        assert!(IsWindowVisible(app.documents[1].window.0).as_bool());
        assert!(IsWindowVisible(app.documents[2].window.0).as_bool());
        assert!(!IsWindowVisible(app.documents[3].window.0).as_bool());

        // In-place rename updates group name without resetting preview or touching pin visibility.
        let GroupOutcome::Refresh {
            snapshot: renamed,
            sync_preview,
        } = app.step_group_flyout(
            &flag,
            &mut thumbs,
            Some(GroupAction::RenameGroup {
                id: g1_id.clone(),
                name: "视觉稿".into(),
            }),
        )
        else {
            panic!("expected rename refresh");
        };
        assert!(!sync_preview);
        assert_eq!(renamed.groups[1].name, "视觉稿");
        assert!(!IsWindowVisible(app.documents[3].window.0).as_bool());

        // CycleDesktop advances to Group(0) directly on desktop and hides p2 + p3.
        let GroupOutcome::Refresh {
            snapshot: cycled,
            sync_preview,
        } = app.step_group_flyout(&flag, &mut thumbs, Some(GroupAction::CycleDesktop))
        else {
            panic!("expected cycle refresh");
        };
        assert!(sync_preview);
        assert_eq!(cycled.desktop_active, vec![g1]);
        assert!(IsWindowVisible(app.documents[1].window.0).as_bool());
        assert!(!IsWindowVisible(app.documents[2].window.0).as_bool());
        assert!(!IsWindowVisible(app.documents[3].window.0).as_bool());

        // Removing a pin from a hidden group transfers ownership to the filter.
        let _ = app.step_group_flyout(
            &flag,
            &mut thumbs,
            Some(GroupAction::RemovePin {
                unit: p2.clone(),
                group: g2_id.clone(),
            }),
        );
        assert!(app.workspace.group_of(&p2).is_none());
        assert!(!IsWindowVisible(app.documents[2].window.0).as_bool());
        assert!(app.switch_hidden_ungrouped.contains(&p2));
        // Apply empty slice restores All (p1, p2, p3 all visible).
        let GroupOutcome::Refresh {
            snapshot: restored, ..
        } = app.step_group_flyout(
            &flag,
            &mut thumbs,
            Some(GroupAction::ApplyVisibleGroups(Vec::new())),
        )
        else {
            panic!("expected all refresh");
        };
        assert!(restored.desktop_active.is_empty());
        for i in 1..=3 {
            assert!(IsWindowVisible(app.documents[i].window.0).as_bool());
        }
        assert_eq!(p3, app.documents[3].state.unit_id);

        // Deleting both custom groups keeps the flyout open on built-in "未分组" holding all 3 pins.
        let mut staged = GroupSession::default();
        let _ = staged.step(&mut app, &flag, Some(GroupAction::DeleteGroup(g2_id)));
        assert_eq!(app.workspace.groups().len(), 2);
        let GroupOutcome::Refresh {
            snapshot: only_ungrouped,
            ..
        } = staged.step(&mut app, &flag, Some(GroupAction::DeleteGroup(g1_id)))
        else {
            panic!("expected refresh with permanent ungrouped row");
        };
        assert_eq!(app.workspace.groups().len(), 1);
        staged.finish(&mut app).unwrap();
        assert!(app.workspace.groups().is_empty());
        assert_eq!(only_ungrouped.groups.len(), 1);
        assert_eq!(only_ungrouped.groups[0].id, GroupFilterId::Ungrouped);
        assert_eq!(only_ungrouped.groups[0].count, 3);
        for i in 1..=3 {
            assert!(IsWindowVisible(app.documents[i].window.0).as_bool());
        }
    });
}
