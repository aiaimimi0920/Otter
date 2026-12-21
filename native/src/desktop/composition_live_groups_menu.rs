//! Themed native-menu builder for Live pin grouping, kept in 1:1 parity with static pin menus.
use super::{CREATE, HIDE, JOIN, LEAVE, SHOW_ALL, SOLO, SOLO_UNGROUPED, UNLOCK};
use crate::desktop::composition::live::window::State;

pub(in crate::desktop::composition::live::window) fn menu_item(
    state: &State,
) -> Option<crate::native_menu::Item> {
    let control = state.groups.borrow();
    let view = control.view.as_ref()?;
    let new_group_chord = control.new_group_chord;
    let tr = crate::ui_text::text;
    let entry =
        |command: usize, label: String, enabled: bool, checked: bool, accent: Option<u32>| {
            crate::native_menu::Item {
                delete: None,
                preview: None,
                thumbnail: None,
                accent,
                command,
                label,
                enabled,
                checked,
                radio: false,
                default: false,
                separator: false,
                children: None,
            }
        };
    let sep = || crate::native_menu::Item {
        delete: None,
        preview: None,
        thumbnail: None,
        accent: None,
        command: 0,
        label: String::new(),
        enabled: false,
        checked: false,
        radio: false,
        default: false,
        separator: true,
        children: None,
    };
    let mut children = Vec::with_capacity(view.groups.len() + 9);
    if !view.groups.is_empty() {
        children.push(entry(
            LEAVE,
            crate::desktop::group_menu::catalog::ungrouped_row_label(view.ungrouped_count, true),
            true,
            view.current.is_none(),
            Some(otter_core::group_palette::UNGROUPED_ACCENT_RGB),
        ));
        for (index, group) in view.groups.iter().enumerate() {
            let current = view.current.as_ref() == Some(&group.id);
            let count = view.member_counts.get(index).copied().unwrap_or(0);
            let label = crate::desktop::group_menu::catalog::row_label(group, count, true);
            children.push(entry(
                JOIN + index * 16,
                label,
                true,
                current,
                Some(otter_core::group_palette::color_for_index(index)),
            ));
        }
        children.push(sep());
    }
    children.push(entry(
        CREATE,
        crate::desktop::group_menu::catalog::new_group_menu_label(new_group_chord),
        true,
        false,
        None,
    ));
    let current_group = view
        .current
        .as_ref()
        .and_then(|id| view.groups.iter().enumerate().find(|(_, g)| &g.id == id));
    if let Some((_, group)) = current_group {
        children.push(sep());
        children.push(entry(
            SOLO,
            tr("workspace-menu-solo-group").into(),
            true,
            false,
            None,
        ));
        children.push(entry(
            HIDE,
            tr("workspace-menu-hide-group").into(),
            true,
            false,
            None,
        ));
        if group.locked {
            children.push(entry(
                UNLOCK,
                tr("workspace-menu-unlock-group").into(),
                true,
                false,
                None,
            ));
        }
    } else if !view.groups.is_empty() {
        children.push(sep());
        children.push(entry(
            SOLO_UNGROUPED,
            tr("workspace-menu-solo-group").into(),
            true,
            false,
            None,
        ));
    }
    if view.groups.iter().any(|g| g.hidden) || view.solo_active {
        children.push(sep());
        children.push(entry(
            SHOW_ALL,
            tr("tray-groups-show-all").into(),
            true,
            false,
            None,
        ));
    }
    let (label, accent) = match current_group {
        Some((index, group)) => (
            crate::ui_text::format1(
                "workspace-menu-group-named",
                "name",
                group.name.replace('&', "&&"),
            ),
            Some(otter_core::group_palette::color_for_index(index)),
        ),
        None if !view.groups.is_empty() => (
            crate::ui_text::format1(
                "workspace-menu-group-named",
                "name",
                tr("workspace-group-ungrouped"),
            ),
            Some(otter_core::group_palette::UNGROUPED_ACCENT_RGB),
        ),
        None => (tr("workspace-menu-group").into(), None),
    };
    Some(crate::native_menu::Item {
        delete: None,
        preview: None,
        thumbnail: None,
        accent,
        command: 0,
        label,
        enabled: true,
        checked: false,
        radio: false,
        default: false,
        separator: false,
        children: Some(children),
    })
}
