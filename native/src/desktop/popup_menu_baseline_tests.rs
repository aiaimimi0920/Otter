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
        let mut t = contents.tree;
        assert!(t[3].enabled);
        assert_eq!(
            t.remove(3).command,
            crate::desktop::application::SAVE_PNG_DEFAULT
        );
        assert_eq!(t.len(), 13);
        for (i, id) in [
            (0, copy_job::COMMAND),
            (2, context_menu::EXPORT),
            (6, pin_palette_dock::COMMAND),
            (8, reference::SET),
            (9, group_lock::pin::COMMAND),
            (12, reference::RECYCLE),
        ] {
            assert_eq!(t[i].command, id, "row {i}");
        }
        assert!(!t[8].enabled);
        for i in [4, 7, 11] {
            assert!(t[i].separator)
        }
        let copy = t[1].children.as_ref().unwrap();
        assert!(copy[0].label.ends_with("\tCtrl+4") && copy[1].separator);
        let copy = &copy[2..];
        let save = t[3].children.as_ref().unwrap();
        assert_eq!(
            copy.iter().map(|i| i.command).collect::<Vec<_>>(),
            [
                copy_job::COMMAND_BEAUTIFIED,
                ai::COMMAND,
                ai::BUNDLE,
                out::PUSH
            ]
        );
        assert_eq!(
            save.iter().map(|i| i.command).collect::<Vec<_>>(),
            [vault_export::COMMAND, out::PRINT]
        );
        assert_eq!(copy[3].label, crate::ui_text::text("pin-mcp-menu"));
        assert!(!copy[3].label.contains('\t') && !save[0].label.contains('\t'));
        assert!(save[1].label.ends_with("\tCtrl+P"));
        for (i, key) in [(0, "Ctrl+C"), (2, "Ctrl+S")] {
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
        let groups = t[10].children.as_ref().unwrap();
        assert_eq!(groups[0].command, crate::desktop::group_menu::CREATE);
        assert_eq!(t.iter().filter(|i| i.children.is_some()).count(), 4);
        state.group_locked.set(true);
        let locked = context_menu::build(&state).unwrap();
        let mut tree = crate::native_menu::snapshot(locked.0).unwrap();
        assert_eq!(
            tree.remove(3).command,
            crate::desktop::application::SAVE_PNG_DEFAULT
        );
        assert!(tree[0].enabled && tree[2].enabled);
        for (i, child) in [(1, 0), (1, 2), (3, 0)] {
            assert!(t[i].children.as_ref().unwrap()[child].enabled);
            assert!(!tree[i].children.as_ref().unwrap()[child].enabled);
        }
        state.group_locked.set(false);
        let mut policy = state.pin_interaction.get();
        policy.force_redaction = true;
        state.pin_interaction.set(policy);
        use crate::shortcut_policy::{Chord, CTRL, SHIFT};
        for (action, key) in [("pin.copy-mcp", b'K'), ("pin.export-vault", b'J')] {
            state.shortcut_policy.borrow_mut().set_chord(
                action,
                Some(Chord {
                    key,
                    modifiers: CTRL | SHIFT,
                }),
            );
        }
        let updated = context_menu::build(&state).unwrap();
        let mut tree = crate::native_menu::snapshot(updated.0).unwrap();
        assert_eq!(
            tree.remove(3).command,
            crate::desktop::application::SAVE_PNG_DEFAULT
        );
        let copy = tree[1].children.as_ref().unwrap();
        let copy = &copy[2..];
        assert_eq!(copy[2].label, crate::ui_text::text("ai-bundle-private"));
        assert!(copy[3].label.ends_with("\tCtrl+Shift+K"));
        assert!(tree[3].children.as_ref().unwrap()[0]
            .label
            .ends_with("\tCtrl+Shift+J"));
    }
}
