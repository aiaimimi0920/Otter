//! Group catalogs provide management for groups without members; parent menus release successfully attached submenus together.
use super::*;
use crate::workspace::Group;
#[cfg(test)]
use windows::core::w;
use windows::core::HSTRING;
pub(in crate::desktop) const RENAME_BASE: usize = 0x5200;
pub(in crate::desktop) const DELETE_BASE: usize = 0x5300;
pub(in crate::desktop) const CLOSE_BASE: usize = 0x5400;
pub(in crate::desktop) const LOCK_BASE: usize = 0x5500;
pub(in crate::desktop) const HIDE_BASE: usize = 0x5600;
const BASES: [usize; 5] = [RENAME_BASE, DELETE_BASE, CLOSE_BASE, LOCK_BASE, HIDE_BASE];

struct Menu(Option<HMENU>);
impl Drop for Menu {
    fn drop(&mut self) {
        if let Some(menu) = self.0 {
            unsafe {
                let _ = DestroyMenu(menu);
            }
        }
    }
}

pub(in crate::desktop) fn row_label(group: &Group, count: usize, escape_mnemonic: bool) -> String {
    let base = if escape_mnemonic {
        group.name.replace('&', "&&")
    } else {
        group.name.clone()
    };
    if group.hidden {
        format!(
            "{base}\t{}",
            crate::ui_text::text("workspace-menu-group-hidden")
        )
    } else if count == 0 {
        format!(
            "{base}\t{}",
            crate::ui_text::text("workspace-menu-group-empty")
        )
    } else {
        format!("{base}\t{count}")
    }
}

pub(in crate::desktop) fn ungrouped_row_label(count: usize, escape_mnemonic: bool) -> String {
    let raw = crate::ui_text::text("workspace-group-ungrouped");
    let base = if escape_mnemonic {
        raw.replace('&', "&&")
    } else {
        raw.into()
    };
    if count == 0 {
        format!(
            "{base}\t{}",
            crate::ui_text::text("workspace-menu-group-empty")
        )
    } else {
        format!("{base}\t{count}")
    }
}

pub(in crate::desktop) fn new_group_menu_label(
    chord: Option<crate::shortcut_policy::Chord>,
) -> String {
    let base = crate::ui_text::text("workspace-menu-new-group");
    match chord {
        Some(c) => format!("{base}\t{}", c.label()),
        None => base.into(),
    }
}

pub(in crate::desktop) fn decorate_menu_tree(
    state: &State,
    items: &mut [crate::native_menu::Item],
) {
    let groups = state.group_catalog.borrow();
    if groups.is_empty() {
        return;
    }
    let current = current_accent(state).or(Some(otter_core::group_palette::UNGROUPED_ACCENT_RGB));
    decorate_items(&groups, current, items);
}

fn decorate_items(
    groups: &[Group],
    current_accent: Option<u32>,
    items: &mut [crate::native_menu::Item],
) {
    for item in items {
        if let Some(children) = item.children.as_mut() {
            if let Some(rgb) = current_accent {
                if children.iter().any(|child| child.command == CREATE) {
                    item.accent = Some(rgb);
                }
            }
            decorate_items(groups, current_accent, children);
            continue;
        }
        if item.command == ASSIGN_UNGROUPED {
            item.accent = Some(otter_core::group_palette::UNGROUPED_ACCENT_RGB);
            continue;
        }
        let index = [JOIN_BASE, SHOW_BASE, HIDE_BASE, DELETE_BASE]
            .into_iter()
            .find_map(|base| {
                item.command
                    .checked_sub(base)
                    .filter(|&offset| offset < crate::workspace::MAX_UNITS)
            });
        if let Some(idx) = index.filter(|&idx| idx < groups.len()) {
            item.accent = Some(otter_core::group_palette::color_for_index(idx));
        }
    }
}

pub(in crate::desktop) unsafe fn append_pin_menu(parent: HMENU, state: &State) -> Result<()> {
    let groups = state.group_catalog.borrow();
    let meta = state.group_meta.borrow();
    let current = state.group_id.borrow().clone();
    let current_group = current
        .as_ref()
        .and_then(|id| groups.iter().find(|g| g.id == *id));
    let sub = CreatePopupMenu()?;
    let mut owner = Menu(Some(sub));
    if !groups.is_empty() {
        let ungrouped_checked = if current_group.is_none() {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        };
        AppendMenuW(
            sub,
            MF_STRING | ungrouped_checked,
            ASSIGN_UNGROUPED,
            &HSTRING::from(ungrouped_row_label(meta.ungrouped_count, true)),
        )?;
        for (index, group) in groups.iter().enumerate() {
            let checked = if current.as_ref() == Some(&group.id) {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
            AppendMenuW(
                sub,
                MF_STRING | checked,
                JOIN_BASE + index,
                &HSTRING::from(row_label(group, meta.count(index), true)),
            )?;
        }
        AppendMenuW(sub, MF_SEPARATOR, 0, None)?;
    }
    let new_group_chord = state.shortcut_policy.borrow().chord("pin.group-new");
    AppendMenuW(
        sub,
        MF_STRING,
        CREATE,
        &HSTRING::from(new_group_menu_label(new_group_chord)),
    )?;
    if let Some(group) = current_group {
        AppendMenuW(sub, MF_SEPARATOR, 0, None)?;
        AppendMenuW(
            sub,
            MF_STRING,
            SOLO,
            &HSTRING::from(crate::ui_text::text("workspace-menu-solo-group")),
        )?;
        AppendMenuW(
            sub,
            MF_STRING,
            HIDE,
            &HSTRING::from(crate::ui_text::text("workspace-menu-hide-group")),
        )?;
        if group.locked {
            AppendMenuW(
                sub,
                MF_STRING,
                LOCK,
                &HSTRING::from(crate::ui_text::text("workspace-menu-unlock-group")),
            )?;
        }
    } else if !groups.is_empty() {
        AppendMenuW(sub, MF_SEPARATOR, 0, None)?;
        AppendMenuW(
            sub,
            MF_STRING,
            SOLO_UNGROUPED,
            &HSTRING::from(crate::ui_text::text("workspace-menu-solo-group")),
        )?;
    }
    if groups.iter().any(|g| g.hidden) || meta.solo_active {
        AppendMenuW(sub, MF_SEPARATOR, 0, None)?;
        AppendMenuW(
            sub,
            MF_STRING,
            SHOW_ALL,
            &HSTRING::from(crate::ui_text::text("tray-groups-show-all")),
        )?;
    }
    let title = match current_group {
        Some(group) => crate::ui_text::format1(
            "workspace-menu-group-named",
            "name",
            group.name.replace('&', "&&"),
        ),
        None if !groups.is_empty() => crate::ui_text::format1(
            "workspace-menu-group-named",
            "name",
            crate::ui_text::text("workspace-group-ungrouped"),
        ),
        None => crate::ui_text::text("workspace-menu-group").into(),
    };
    AppendMenuW(
        parent,
        MF_POPUP | MF_STRING,
        sub.0 as usize,
        &HSTRING::from(title),
    )?;
    owner.0 = None;
    Ok(())
}

#[cfg(test)]
unsafe fn append(parent: HMENU, groups: &[Group], current: Option<&UnitId>) -> Result<()> {
    for (index, group) in groups.iter().enumerate() {
        let handle = CreatePopupMenu()?;
        let mut owner = Menu(Some(handle));
        AppendMenuW(
            handle,
            MF_STRING
                | if current == Some(&group.id) {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
            JOIN_BASE + index,
            &HSTRING::from(crate::ui_text::text("workspace-menu-join-group")),
        )?;
        for (base, label) in [
            (RENAME_BASE, "workspace-menu-rename-group"),
            (
                if group.hidden { SHOW_BASE } else { HIDE_BASE },
                if group.hidden {
                    "workspace-menu-show-group"
                } else {
                    "workspace-menu-hide-group"
                },
            ),
            (
                LOCK_BASE,
                if group.locked {
                    "workspace-menu-unlock-group"
                } else {
                    "workspace-menu-lock-group"
                },
            ),
            (DELETE_BASE, "workspace-menu-delete-group"),
            (CLOSE_BASE, "workspace-menu-close-group"),
        ] {
            AppendMenuW(
                handle,
                MF_STRING,
                base + index,
                &HSTRING::from(crate::ui_text::text(label)),
            )?;
        }
        AppendMenuW(
            parent,
            MF_POPUP | MF_STRING,
            handle.0 as usize,
            &HSTRING::from(group.name.replace('&', "&&")),
        )?;
        owner.0 = None; // The parent menu takes submenu ownership and still recursively frees it on later failure.
    }
    Ok(())
}
pub(super) fn handles(command: usize) -> bool {
    BASES
        .iter()
        .any(|base| (*base..*base + crate::workspace::MAX_UNITS).contains(&command))
}
pub(super) unsafe fn execute(hwnd: HWND, state: &State, command: usize) -> Result<()> {
    execute_with(hwnd, state, command, |name| {
        super::super::shape_dialog::show_group_name(hwnd, name)
    })
}
pub(in crate::desktop) unsafe fn execute_with(
    hwnd: HWND,
    state: &State,
    command: usize,
    rename: impl FnOnce(String) -> Option<String>,
) -> Result<()> {
    let Some(base) = BASES
        .iter()
        .copied()
        .find(|base| (*base..*base + crate::workspace::MAX_UNITS).contains(&command))
    else {
        return Ok(());
    };
    let Some(group) = state.group_catalog.borrow().get(command - base).cloned() else {
        return Ok(());
    };
    let request = match base {
        RENAME_BASE => {
            let value = {
                let Some(_guard) = super::super::file_dialog::Guard::begin(&state.file_dialog)
                else {
                    return Ok(());
                };
                rename(group.name)
            };
            let Some(value) = value else {
                return Ok(());
            };
            if !IsWindow(Some(hwnd)).as_bool()
                || !state
                    .group_catalog
                    .borrow()
                    .iter()
                    .any(|entry| entry.id == group.id)
            {
                return Ok(());
            }
            Request::Rename(group.id, value)
        }
        DELETE_BASE => Request::Delete(group.id),
        CLOSE_BASE => Request::Close(group.id),
        LOCK_BASE => Request::SetLocked(group.id, !group.locked),
        _ => Request::SetHidden(group.id, true),
    };
    queue(hwnd, state, request)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_ranges_are_bounded_and_do_not_overlap_existing_groups() {
        for base in BASES {
            assert!(handles(base));
            assert!(handles(base + crate::workspace::MAX_UNITS - 1));
            assert!(!handles(base + crate::workspace::MAX_UNITS));
            assert!(super::super::super::group_lock::allows(base));
        }
        assert!(!handles(JOIN_BASE));
        assert!(!handles(SHOW_BASE));
    }
    #[test]
    fn catalog_builds_owned_submenus_with_checked_membership() {
        unsafe {
            let parent = Menu(Some(CreatePopupMenu().unwrap()));
            let group = Group {
                id: UnitId::parse("empty").unwrap(),
                name: "空&组".into(),
                hidden: true,
                locked: true,
            };
            append(
                parent.0.unwrap(),
                std::slice::from_ref(&group),
                Some(&group.id),
            )
            .unwrap();
            assert_eq!(GetMenuItemCount(parent.0), 1);
            let child = GetSubMenu(parent.0.unwrap(), 0);
            assert_eq!(GetMenuItemCount(Some(child)), 6);
            assert_eq!(GetMenuItemID(child, 0), JOIN_BASE as u32);
            assert_eq!(GetMenuItemID(child, 2), SHOW_BASE as u32);
            assert_ne!(
                GetMenuState(child, JOIN_BASE as u32, MF_BYCOMMAND) & MF_CHECKED.0,
                0
            );
            let edit = super::super::super::context_menu::APPLY_STYLE;
            AppendMenuW(child, MF_STRING, edit, w!("编辑测试")).unwrap();
            let state = State::new(None, false).unwrap();
            state.group_locked.set(true);
            super::super::super::group_lock::restrict_menu(parent.0.unwrap(), &state);
            assert_ne!(
                GetMenuState(child, edit as u32, MF_BYCOMMAND) & MF_GRAYED.0,
                0
            );
            assert_eq!(
                GetMenuState(child, DELETE_BASE as u32, MF_BYCOMMAND) & MF_GRAYED.0,
                0
            );
        }
    }
    #[test]
    fn streamlined_pin_menu_decorates_group_accents_and_surfaces_manual_empty_cleanup() {
        unsafe {
            let state = State::new(None, true).unwrap();
            let g1 = Group {
                id: UnitId::parse("g1").unwrap(),
                name: "设计参考".into(),
                hidden: false,
                locked: false,
            };
            let g2 = Group {
                id: UnitId::parse("g2").unwrap(),
                name: "空占位".into(),
                hidden: false,
                locked: false,
            };
            *state.group_catalog.borrow_mut() = vec![g1.clone(), g2.clone()];
            *state.group_meta.borrow_mut() = Meta {
                member_counts: vec![2, 0],
                ungrouped_count: 1,
                solo_active: true,
            };
            *state.group_id.borrow_mut() = Some(g1.id.clone());

            let parent = Menu(Some(CreatePopupMenu().unwrap()));
            append_pin_menu(parent.0.unwrap(), &state).unwrap();
            let mut tree = crate::native_menu::snapshot(parent.0.unwrap()).unwrap();
            decorate_menu_tree(&state, &mut tree);

            assert_eq!(tree.len(), 1);
            assert_eq!(
                tree[0].accent,
                Some(otter_core::group_palette::color_for_index(0))
            );
            let sub = tree[0].children.as_ref().unwrap();
            assert_eq!(sub[0].command, ASSIGN_UNGROUPED);
            assert!(!sub[0].checked);
            assert_eq!(
                sub[0].accent,
                Some(otter_core::group_palette::UNGROUPED_ACCENT_RGB)
            );
            assert_eq!(sub[1].command, JOIN_BASE);
            assert!(sub[1].checked);
            assert_eq!(
                sub[1].accent,
                Some(otter_core::group_palette::color_for_index(0))
            );
            assert_eq!(sub[2].command, JOIN_BASE + 1);
            assert!(!sub[2].checked);
            assert_eq!(
                sub[2].accent,
                Some(otter_core::group_palette::color_for_index(1))
            );
            assert!(sub
                .iter()
                .any(|i| i.command == CREATE && i.label.ends_with("\tCtrl+G")));
            assert!(sub.iter().any(|i| i.command == SOLO));
            assert!(sub.iter().any(|i| i.command == HIDE));
            assert!(sub.iter().any(|i| i.command == SHOW_ALL));
            // Group management (rename/delete/clean-empty) belongs in the tray flyout, not pin menus.
            assert!(sub.iter().all(|i| {
                !matches!(i.command, LEAVE | RENAME | DELETE | LOCK | CLOSE) && i.children.is_none()
            }));
        }
    }
}
