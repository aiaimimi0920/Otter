//! Check the pin contributions in the final owner-drawn menu tree.
use super::*;
use crate::desktop::{context_menu, reference_ui as reference};
#[test]
fn final_pin_tree_retains_favorite_binding_without_tray_or_clipboard_roots() {
    use crate::desktop::{
        ai_clipboard_handoff as ai, copy_job, group_lock, pin_egress_shortcuts as out,
        pin_palette_dock, vault_export,
    };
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
        assert_eq!(t.len(), 17);
        for (i, id) in [
            (0, copy_job::COMMAND),
            (1, copy_job::COMMAND_BEAUTIFIED),
            (2, ai::COMMAND),
            (3, ai::BUNDLE),
            (4, out::PUSH),
            (5, context_menu::EXPORT),
            (6, vault_export::COMMAND),
            (9, pin_palette_dock::COMMAND),
            (10, out::PRINT),
            (13, reference::SET),
            (14, group_lock::pin::COMMAND),
            (16, reference::RECYCLE),
        ] {
            assert_eq!(t[i].command, id, "row {i}");
        }
        assert!(!t[13].enabled);
        for i in [7, 12, 15] {
            assert!(t[i].separator)
        }
        for (i, key) in [
            (0, "Ctrl+C"),
            (4, "Ctrl+Shift+L"),
            (5, "Ctrl+S"),
            (10, "Ctrl+P"),
        ] {
            assert!(
                t[i].label.ends_with(&format!("\t{key}")),
                "{:?}",
                t[i].label
            )
        }
        let arts = t[8].children.as_ref().unwrap();
        assert_eq!(arts.len(), 1);
        assert_eq!(arts[0].command, crate::desktop::capability_catalog::COMMAND);
        assert!(arts[0].label.ends_with("\tShift+1"));
        let groups = t[11].children.as_ref().unwrap();
        assert_eq!(groups[0].command, crate::desktop::group_menu::CREATE);
        assert_eq!(t.iter().filter(|i| i.children.is_some()).count(), 2);
    }
}
