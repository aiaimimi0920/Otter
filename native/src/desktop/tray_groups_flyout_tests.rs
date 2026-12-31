use super::*;
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
};

fn sample_snapshot() -> GroupSnapshot {
    let g1 = UnitId::parse("g1").unwrap();
    let g2 = UnitId::parse("g2").unwrap();
    let g3 = UnitId::parse("g3").unwrap();
    let p1 = UnitId::parse("p1").unwrap();
    let p2 = UnitId::parse("p2").unwrap();
    let p3 = UnitId::parse("p3").unwrap();
    GroupSnapshot {
        deleted: None,
        groups: vec![
            GroupTab {
                id: GroupFilterId::Ungrouped,
                name: "未分组".into(),
                color: 0x94a3b8,
                count: 1,
            },
            GroupTab {
                id: GroupFilterId::Group(g1.clone()),
                name: "设计参考".into(),
                color: 0xd9ff38,
                count: 1,
            },
            GroupTab {
                id: GroupFilterId::Group(g2.clone()),
                name: "竞品对比".into(),
                color: 0x38bdf8,
                count: 1,
            },
            GroupTab {
                id: GroupFilterId::Group(g3),
                name: "空分组".into(),
                color: 0xfb923c,
                count: 0,
            },
        ],
        desktop_active: Vec::new(),
        pins: vec![
            PinCard {
                unit_id: p1,
                group_id: Some(g1),
                group_color: Some(0xd9ff38),
                width: 400,
                height: 300,
                is_live: false,
                thumb: None,
            },
            PinCard {
                unit_id: p2,
                group_id: Some(g2),
                group_color: Some(0x38bdf8),
                width: 240,
                height: 160,
                is_live: true,
                thumb: None,
            },
            PinCard {
                unit_id: p3,
                group_id: None,
                group_color: Some(0x94a3b8),
                width: 500,
                height: 200,
                is_live: false,
                thumb: None,
            },
        ],
    }
}

fn center(r: RECT) -> POINT {
    POINT {
        x: (r.left + r.right) / 2,
        y: (r.top + r.bottom) / 2,
    }
}

fn click_at(m: &mut GroupModel, pt: POINT, now: Instant) -> Option<GroupAction> {
    m.input_at(WM_LBUTTONDOWN, 0, pt, false, now);
    m.input_at(WM_LBUTTONUP, 0, pt, false, now)
}

#[test]
fn delete_undo_hit_is_separate_from_rows_and_apply() {
    for dpi in [96, 144, 192] {
        let mut m = GroupModel::default();
        m.dpi = dpi;
        let mut snapshot = sample_snapshot();
        m.apply_snapshot(sample_snapshot(), true);
        let group = snapshot.groups.remove(1);
        m.preview_selected = vec![group.id.clone()];
        let row = m.rail_rows().into_iter().find(|(i, _)| *i == 1).unwrap().1;
        let delete = center(m.group_delete_button_for(1, row).unwrap());
        assert_eq!(
            click_at(&mut m, delete, Instant::now()),
            Some(GroupAction::DeleteGroup(
                group.id.custom_id().unwrap().clone()
            ))
        );
        snapshot.deleted = Some(group.name);
        m.apply_snapshot(snapshot, false);
        assert!(m.preview_selected.is_empty());
        let undo = m.undo_rect();
        assert!(undo.bottom < m.apply_button_rect().top);
        assert_eq!(
            click_at(&mut m, center(undo), Instant::now()),
            Some(GroupAction::UndoDelete)
        );
        m.apply_snapshot(sample_snapshot(), false);
        assert_eq!(m.preview_selected, vec![group.id]);
        assert_ne!(m.hit(center(undo)), Some(GroupHit::UndoDelete));
    }
}
#[test]
fn group_theme_preserves_pending_preview_group_colors_and_pin_pixels() {
    use crate::desktop::{
        modal_bitmap_fixture, strip_theme, tray_groups_flyout_paint, workspace_window_fixture,
    };
    use neuro_mini_ui::theme::{Feedback, Graphite, Preference};
    use windows::Win32::Graphics::{
        Direct2D::Common::D2D_SIZE_U,
        Gdi::{GdiFlush, GetPixel},
    };

    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _language = modal_bitmap_fixture::access_language();
        let mut snapshot = sample_snapshot();
        snapshot.pins[0].thumb =
            Some(Thumbnail::from_rgba(2, 1, &[21, 81, 143, 255].repeat(2)).unwrap());
        let mut m = GroupModel::default();
        m.apply_snapshot(snapshot, true);
        let rows: Vec<_> = m.rail_rows().map(|(_, row)| row).collect();
        for &row in &rows[1..=2] {
            assert_eq!(click_at(&mut m, center(row), Instant::now()), None);
        }
        let card = m.grid().next().unwrap().1;
        let remove = m.card_remove_button(card, 0).unwrap();
        assert_eq!(m.input(WM_MOUSEMOVE, 0, center(remove), false), None);
        let size = D2D_SIZE_U {
            width: PANEL_WIDTH as u32,
            height: PANEL_HEIGHT as u32,
        };
        for (mode, theme, suffix) in [
            (Preference::Light, Graphite::Light, "light"),
            (Preference::Dark, Graphite::Dark, "dark"),
        ] {
            strip_theme::publish(mode);
            let dib = crate::software_dib::Bitmap::new(size).unwrap();
            tray_groups_flyout_paint::paint(dib.dc(), &m);
            GdiFlush().ok().unwrap();
            let pixel = |x, y| GetPixel(dib.dc(), x, y).0.swap_bytes() >> 8;
            let c = theme.colors();
            assert_eq!(pixel(4, 12), c.background, "{suffix} rail");
            assert_eq!(pixel(PANEL_WIDTH - 4, 120), c.panel, "{suffix} shell");
            assert_eq!(pixel(RAIL_WIDTH - 1, 120), c.line, "{suffix} divider");
            assert_eq!(
                pixel(rows[2].left, center(rows[2]).y),
                0x38bdf8,
                "{suffix} group"
            );
            assert_eq!(
                pixel(center(card).x, card.top + 35),
                0x15518f,
                "{suffix} thumbnail"
            );
            assert_eq!(
                pixel(remove.left, center(remove).y),
                Feedback::Danger.ink(theme)
            );
            assert_eq!(m.hot, Some(GroupHit::RemovePin(0)));
            assert_eq!(m.visible_pins, [0, 1]);
            assert!(m.is_dirty() && m.snapshot.desktop_active.is_empty());
            strip_theme::samples::save_pixels(
                &format!("tray-groups-{suffix}"),
                size,
                &dib.pixels(),
            );
        }
        let apply = center(m.apply_button_rect());
        let expected = vec![
            m.snapshot.groups[1].id.clone(),
            m.snapshot.groups[2].id.clone(),
        ];
        assert_eq!(
            click_at(&mut m, apply, Instant::now()),
            Some(GroupAction::ApplyVisibleGroups(expected))
        );
    });
}

#[test]
fn preview_multi_select_includes_ungrouped_stays_local_until_apply_and_protects_ungrouped_row() {
    let mut m = GroupModel::default();
    m.dpi = 96;
    m.apply_snapshot(sample_snapshot(), true);
    assert!(m.is_preview_all());
    assert!(!m.is_dirty());
    assert_eq!(m.visible_pins, [0, 1, 2]);
    assert!(m.revert_button_rect().is_none());

    let t0 = Instant::now();
    let rows: Vec<RECT> = m.rail_rows().map(|(_, r)| r).collect();
    assert_eq!(rows.len(), 4);
    assert!(m.group_delete_button_for(0, rows[0]).is_none());

    // Built-in "未分组" (row 0) has no delete × and ignores rapid double-click rename.
    let ungrouped_corner = center(m.group_delete_button(rows[0]));
    assert_eq!(m.hit(ungrouped_corner), Some(GroupHit::Group(0)));
    let ungrouped_pt = POINT {
        x: rows[0].left + 40,
        y: (rows[0].top + rows[0].bottom) / 2,
    };
    assert_eq!(click_at(&mut m, ungrouped_pt, t0), None);
    assert_eq!(m.visible_pins, [2]);
    assert_eq!(
        click_at(&mut m, ungrouped_pt, t0 + Duration::from_millis(90)),
        None
    );
    assert!(!m.is_editing());
    assert!(m.is_preview_all());

    // Selecting "未分组" + "设计参考" previews both p1 and ungrouped p3 simultaneously.
    assert_eq!(
        click_at(&mut m, ungrouped_pt, t0 + Duration::from_secs(1)),
        None
    );
    let g1_pt = POINT {
        x: rows[1].left + 40,
        y: (rows[1].top + rows[1].bottom) / 2,
    };
    assert_eq!(
        click_at(&mut m, g1_pt, t0 + Duration::from_millis(1600)),
        None
    );
    assert!(m.is_dirty());
    assert_eq!(m.visible_pins, [0, 2]);
    assert_eq!(m.preview_selected.len(), 2);

    // Apply emits ApplyVisibleGroups with Ungrouped + g1.
    let apply_pt = center(m.apply_button_rect());
    assert_eq!(
        click_at(&mut m, apply_pt, t0 + Duration::from_secs(2)),
        Some(GroupAction::ApplyVisibleGroups(vec![
            GroupFilterId::Ungrouped,
            GroupFilterId::Group(UnitId::parse("g1").unwrap()),
        ]))
    );

    // Revert snaps preview back to desktop state (All).
    let rev_pt = center(m.revert_button_rect().unwrap());
    assert_eq!(click_at(&mut m, rev_pt, t0 + Duration::from_secs(3)), None);
    assert!(m.is_preview_all());
    assert!(!m.is_dirty());

    // Clicking Cycle emits immediate desktop cycle.
    assert_eq!(
        click_at(&mut m, POINT { x: 112, y: 17 }, t0 + Duration::from_secs(4)),
        Some(GroupAction::CycleDesktop)
    );

    // Clicking top-right × on empty custom group (row 3) deletes it directly without confirmation.
    let del_pt = center(m.group_delete_button_for(3, rows[3]).unwrap());
    assert_eq!(
        click_at(&mut m, del_pt, t0 + Duration::from_secs(5)),
        Some(GroupAction::DeleteGroup(UnitId::parse("g3").unwrap()))
    );

    // Clicking a card focuses that pin; in filtered preview hovering card × removes it.
    let first_card = m.grid().next().unwrap().1;
    assert_eq!(
        click_at(&mut m, center(first_card), t0 + Duration::from_secs(6)),
        Some(GroupAction::FocusPin(UnitId::parse("p1").unwrap()))
    );
    assert_eq!(click_at(&mut m, g1_pt, t0 + Duration::from_secs(7)), None);
    let filtered_card = m.grid().next().unwrap().1;
    let rm_pt = center(m.card_remove_button(filtered_card, 0).unwrap());
    assert_eq!(
        click_at(&mut m, rm_pt, t0 + Duration::from_secs(8)),
        Some(GroupAction::RemovePin {
            unit: UnitId::parse("p1").unwrap(),
            group: UnitId::parse("g1").unwrap(),
        })
    );
}

#[test]
fn double_click_group_renames_inline_without_toggling_preview_and_handles_esc_enter() {
    let mut m = GroupModel::default();
    m.dpi = 96;
    m.apply_snapshot(sample_snapshot(), true);
    let row1 = m.rail_rows().nth(1).unwrap().1;
    let pt = POINT {
        x: row1.left + 44,
        y: (row1.top + row1.bottom) / 2,
    };
    let t0 = Instant::now();

    // Rapid double-click restores initial All preview and enters inline edit with select_all.
    assert_eq!(click_at(&mut m, pt, t0), None);
    assert_eq!(m.preview_selected.len(), 1);
    assert_eq!(click_at(&mut m, pt, t0 + Duration::from_millis(120)), None);
    assert!(m.is_preview_all());
    assert!(m.is_editing());

    // Escape cancels inline edit cleanly.
    assert_eq!(m.input(WM_KEYDOWN, 27, POINT::default(), false), None);
    assert!(!m.is_editing());

    // Re-enter inline edit, type CJK name via WM_CHAR, and commit via Enter.
    let t1 = t0 + Duration::from_secs(2);
    click_at(&mut m, pt, t1);
    click_at(&mut m, pt, t1 + Duration::from_millis(100));
    assert!(m.is_editing());
    for u in "视觉定稿".encode_utf16() {
        assert_eq!(m.input(WM_CHAR, u as usize, POINT::default(), false), None);
    }
    assert_eq!(
        m.input(WM_KEYDOWN, 13, POINT::default(), false),
        Some(GroupAction::RenameGroup {
            id: UnitId::parse("g1").unwrap(),
            name: "视觉定稿".into(),
        })
    );
    assert!(!m.is_editing());

    // Clicking outside while editing also commits the new name cleanly.
    let t2 = t1 + Duration::from_secs(2);
    click_at(&mut m, pt, t2);
    click_at(&mut m, pt, t2 + Duration::from_millis(100));
    m.input(WM_KEYDOWN, 65, POINT::default(), true); // Ctrl+A
    for u in "新名字".encode_utf16() {
        m.input(WM_CHAR, u as usize, POINT::default(), false);
    }
    assert_eq!(
        m.input(WM_LBUTTONDOWN, 0, POINT { x: 260, y: 120 }, false),
        Some(GroupAction::RenameGroup {
            id: UnitId::parse("g1").unwrap(),
            name: "新名字".into(),
        })
    );
    assert!(!m.is_editing());
}

#[test]
fn ten_plus_groups_scroll_rail_independently_from_thumbnail_grid() {
    let mut groups = Vec::new();
    groups.push(GroupTab {
        id: GroupFilterId::Ungrouped,
        name: "未分组".into(),
        color: 0x94a3b8,
        count: 0,
    });
    for i in 0..14 {
        groups.push(GroupTab {
            id: GroupFilterId::Group(UnitId::parse(&format!("g{i}")).unwrap()),
            name: format!("分组 {i}"),
            color: 0xd9ff38,
            count: 1,
        });
    }
    let mut pins = Vec::new();
    for i in 0..18 {
        pins.push(PinCard {
            unit_id: UnitId::parse(&format!("p{i}")).unwrap(),
            group_id: Some(UnitId::parse(&format!("g{}", i % 14)).unwrap()),
            group_color: Some(0xd9ff38),
            width: 300,
            height: 200,
            is_live: false,
            thumb: None,
        });
    }
    let mut m = GroupModel::default();
    m.dpi = 96;
    m.apply_snapshot(
        GroupSnapshot {
            deleted: None,
            groups,
            desktop_active: Vec::new(),
            pins,
        },
        true,
    );
    assert!(m.rail_scrollbar().is_some());
    assert!(m.grid_scrollbar().is_some());

    // Wheel over left rail scrolls only rail_scroll.
    m.apply_wheel(-120, POINT { x: 60, y: 150 });
    assert!(m.rail_scroll > 0);
    assert_eq!(m.scroll, 0);

    // Wheel over right canvas scrolls only thumbnail grid scroll.
    let rail_before = m.rail_scroll;
    m.apply_wheel(-120, POINT { x: 260, y: 150 });
    assert_eq!(m.rail_scroll, rail_before);
    assert!(m.scroll > 0);
}
