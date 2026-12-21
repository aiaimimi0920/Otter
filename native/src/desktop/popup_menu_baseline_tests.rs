//! Check the pin contributions in the final owner-drawn menu tree.
use super::*;
use crate::desktop::{context_menu, reference_ui as reference};
#[test]
fn final_pin_tree_retains_favorite_binding_without_tray_or_clipboard_roots() {
    use crate::desktop::{copy_job, group_lock, pin_egress_shortcuts as out, pin_palette_dock};
    unsafe {
        let state = State::new(
            Some(crate::image_decode::Image {
                width: 8,
                height: 8,
                pixels: vec![255; 256].into(),
            }),
            true,
        )
        .unwrap();
        let menu = context_menu::build(&state).unwrap();
        let contents = contents(&state, menu.0, false).unwrap();
        assert!(contents.history.is_none() && contents.frozen.is_some());
        let t = contents.tree;
        assert_eq!(t.len(), 14);
        for (i, id) in [
            (0, copy_job::COMMAND),
            (1, copy_job::COMMAND_BEAUTIFIED),
            (2, out::PUSH),
            (3, context_menu::EXPORT),
            (6, pin_palette_dock::COMMAND),
            (7, out::PRINT),
            (10, reference::SET),
            (11, group_lock::pin::COMMAND),
            (13, reference::RECYCLE),
        ] {
            assert_eq!(t[i].command, id, "row {i}");
        }
        assert!(!t[10].enabled);
        for i in [4, 9, 12] {
            assert!(t[i].separator)
        }
        for (i, key) in [
            (0, "Ctrl+C"),
            (2, "Ctrl+Shift+L"),
            (3, "Ctrl+S"),
            (7, "Ctrl+P"),
        ] {
            assert!(
                t[i].label.ends_with(&format!("\t{key}")),
                "{:?}",
                t[i].label
            )
        }
        let arts = t[5].children.as_ref().unwrap();
        assert_eq!(arts.len(), 1);
        assert_eq!(arts[0].command, crate::desktop::capability_catalog::COMMAND);
        assert!(arts[0].label.ends_with("\tShift+1"));
        let groups = t[8].children.as_ref().unwrap();
        assert_eq!(groups[0].command, crate::desktop::group_menu::CREATE);
        assert_eq!(t.iter().filter(|i| i.children.is_some()).count(), 2);
    }
}
