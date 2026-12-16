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
        assert_eq!(t.len(), 12);
        for (i, id) in [
            (0, copy_job::COMMAND),
            (1, out::PUSH),
            (2, context_menu::EXPORT),
            (5, pin_palette_dock::COMMAND),
            (6, out::PRINT),
            (8, reference::SET),
            (9, group_lock::pin::COMMAND),
            (11, reference::RECYCLE),
        ] {
            assert_eq!(t[i].command, id, "row {i}");
        }
        assert!(!t[8].enabled);
        for i in [3, 7, 10] {
            assert!(t[i].separator)
        }
        for (i, key) in [
            (0, "Ctrl+C"),
            (1, "Ctrl+Shift+L"),
            (2, "Ctrl+S"),
            (6, "Ctrl+P"),
        ] {
            assert!(
                t[i].label.ends_with(&format!("\t{key}")),
                "{:?}",
                t[i].label
            )
        }
        let arts = t[4].children.as_ref().unwrap();
        assert_eq!(arts.len(), 1);
        assert_eq!(arts[0].command, crate::desktop::capability_catalog::COMMAND);
        assert!(arts[0].label.ends_with("\tShift+1"));
        assert_eq!(t.iter().filter(|i| i.children.is_some()).count(), 1);
    }
}
