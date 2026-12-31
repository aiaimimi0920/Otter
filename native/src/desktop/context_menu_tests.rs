//! Menu mapping, host-message routing, and Win32 handle-release verification; no interactive menus.
use super::*;

#[path = "context_menu_input_tests.rs"]
mod input;

#[test]
fn menu_target_rejects_replacement_even_with_same_revision_and_pixels() {
    let image = crate::desktop::image::Image {
        width: 1,
        height: 1,
        pixels: vec![0; 4].into(),
    };
    let mut canvas = crate::desktop::canvas::Canvas::new(Some(image.clone())).unwrap();
    let target = MenuTarget::capture(&canvas);
    assert!(target.matches(&canvas));
    canvas.replace_image(image).unwrap();
    assert_eq!(canvas.editor.revision(), 0);
    assert!(!target.matches(&canvas));
}

#[test]
fn menu_target_rejects_revision_tool_and_selection_changes() {
    let mut canvas = crate::desktop::canvas::Canvas::new(None).unwrap();
    for x in [1.0, 10.0] {
        canvas
            .editor
            .begin(Tool::Brush, crate::viewport::Point { x, y: 1.0 })
            .unwrap();
        canvas.editor.commit();
    }
    canvas.select_tool(Tool::Select);
    let revision = canvas.editor.revision();
    canvas.selected = Some((0, revision));
    let target = MenuTarget::capture(&canvas);
    canvas.viewport.origin.x = 40.0;
    assert!(target.matches(&canvas)); // Window-presentation changes alone do not invalidate menu targets.
    canvas.selected = Some((1, revision));
    assert!(!target.matches(&canvas));
    canvas.selected = Some((0, revision));
    canvas.multi_selection = Some((vec![0, 1], revision));
    assert!(!target.matches(&canvas));
    canvas.multi_selection = None;
    assert!(target.matches(&canvas));
    canvas.select_tool(Tool::Brush);
    assert!(!target.matches(&canvas));
    let target = MenuTarget::capture(&canvas);
    canvas.editor.undo();
    assert!(!target.matches(&canvas));
}

#[test]
fn menu_target_rejects_style_and_crop_mode_changes_without_revision_increment() {
    let mut canvas = crate::desktop::canvas::Canvas::new(None).unwrap();
    let target = MenuTarget::capture(&canvas);
    canvas.crop_mode = true;
    assert!(!target.matches(&canvas));
    canvas.crop_mode = false;
    assert!(target.matches(&canvas));
    let style = canvas
        .editor
        .style()
        .with_color(crate::stroke_style::Color(1, 2, 3));
    canvas.editor.set_style(style);
    assert_eq!(canvas.editor.revision(), 0);
    assert!(!target.matches(&canvas));
}
#[test]
fn command_mapping_does_not_depend_on_keyboard_modifier_state() {
    assert_eq!(tool_for_command(0x52), Some(Tool::Rectangle));
    assert_eq!(tool_for_command(0x51), None); // Q now selects/switches silently and no longer maps to the old rounded-rectangle tool.
    assert_eq!(tool_for_command(0x56), Some(Tool::Pan));
    assert_eq!(tool_for_command(EXPORT), None);
    assert_eq!(tool_for_command(0), None);
}
#[test]
fn native_menu_owns_items_and_releases_handle() {
    unsafe {
        let menu = Menu(CreatePopupMenu().unwrap());
        let handle = menu.0;
        label(handle, COLOR, "画笔颜色", MF_STRING).unwrap();
        assert_eq!(GetMenuItemCount(Some(handle)), 1);
        assert_eq!(GetMenuItemID(handle, 0), COLOR as u32);
        let mut text = [0u16; 32];
        let count = GetMenuStringW(handle, COLOR as u32, Some(&mut text), MF_BYCOMMAND);
        assert_eq!(
            String::from_utf16(&text[..count as usize]).unwrap(),
            "画笔颜色"
        );
        drop(menu);
        assert!(!IsMenu(handle).as_bool());
    }
}
#[test]
fn actual_pin_builder_excludes_migration_and_editing_commands() {
    use crate::desktop::{copy_job, group_lock, reference_ui as r};
    unsafe {
        let state = State::new(None, true).unwrap();
        let m = pin::build(&state).unwrap();
        let mut t = crate::native_menu::snapshot(m.0).unwrap();
        assert!(!t[3].enabled);
        assert_eq!(t.remove(3).command, app::SAVE_PNG_DEFAULT);
        assert_eq!(t.len(), 12);
        for (row, id) in [
            (0, copy_job::COMMAND),
            (2, EXPORT),
            (7, r::SET),
            (8, group_lock::pin::COMMAND),
            (11, r::RECYCLE),
        ] {
            assert_eq!(t[row].command, id, "row {row}");
        }
        assert!(t[4].separator && t[6].separator && t[10].separator);
        assert_eq!(
            t[5].children.as_ref().unwrap().last().unwrap().command,
            crate::desktop::capability_catalog::COMMAND
        );
        assert_eq!(
            t[9].children.as_ref().unwrap()[0].command,
            crate::desktop::group_menu::CREATE
        );
        assert!(!t[0].enabled && !t[2].enabled);
        for (i, id) in [
            (1, copy_job::COMMAND_BEAUTIFIED),
            (3, crate::desktop::vault_export::COMMAND),
        ] {
            let sub = t[i].children.as_ref().unwrap();
            let rest = if i == 1 {
                assert_eq!(sub[0].command, COPY_ALL_OCR_TEXT);
                assert_ne!(sub[0].command, crate::desktop::reference_ui::SET);
                assert!(sub[0].label.ends_with("\tCtrl+4"));
                assert!(!sub[0].enabled && sub[1].separator);
                &sub[2..]
            } else {
                &sub[..]
            };
            assert_eq!(rest.len(), 1);
            assert_eq!(rest[0].command, id);
            assert!(!rest[0].enabled);
        }
        assert!(!t[8].checked);
        state.pin_locked.set(true);
        let locked = pin::build(&state).unwrap();
        assert!(crate::native_menu::snapshot(locked.0).unwrap()[9].checked);
        let children = [GetSubMenu(m.0, 1), GetSubMenu(m.0, 4)];
        drop(m);
        assert!(children.iter().all(|h| !IsMenu(*h).as_bool()));
    }
}
#[test]
fn capture_history_menu_command_avoids_authorization_range_and_opens_history() {
    unsafe {
        assert!(!app::handles(super::super::capture_history_ui::COMMAND));
        assert!(!app::handles(super::super::capture_input::QUICK_SAVE));
        assert!(!app::handles(super::super::capture_input::SILENT_OCR));
        let state = State::new(None, true).unwrap();
        let host = super::super::Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("pin host"),
                WS_OVERLAPPED,
                0,
                0,
                80,
                80,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        execute(host.0, &state, super::super::capture_history_ui::COMMAND).unwrap();
        assert!(state.capture_history.borrow().open.is_some());
    }
}
