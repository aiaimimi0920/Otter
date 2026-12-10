//! Check the pin contributions in the final owner-drawn menu tree.
use super::*;
use crate::desktop::{context_menu, reference_ui as reference};
struct Menu(HMENU);
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            DestroyMenu(self.0).unwrap();
        }
    }
}
#[test]
fn pin_tree_matches_main_order_and_only_adds_clipboard() {
    unsafe {
        let state = State::new(None, true).unwrap();
        let menu = Menu(CreatePopupMenu().unwrap());
        AppendMenuW(
            menu.0,
            MF_STRING,
            context_menu::EXPORT,
            &windows::core::HSTRING::from(crate::ui_text::text("common-save")),
        )
        .unwrap();
        reference::append_menu(menu.0, &state).unwrap();
        let tree = contents(&state, menu.0, false).unwrap().tree;
        let labels: Vec<_> = tree.iter().map(|item| item.label.as_str()).collect();
        let history_label = format!("{}\tCtrl+H", crate::ui_text::text("capture-history-menu"));
        assert_eq!(
            labels,
            [
                crate::ui_text::text("common-save"),
                crate::ui_text::text("common-close"),
                crate::ui_text::text("library-recycle-bin"),
                crate::ui_text::text("library-empty-recycle-bin"),
                "",
                crate::ui_text::text("library-add-favorite"),
                crate::ui_text::text("library-favorites"),
                crate::ui_text::text("library-empty-favorites"),
                "",
                crate::ui_text::text("clipboard-history"),
                history_label.as_str(),
            ]
        );
        for i in [2, 6, 9] {
            assert!(tree[i].children.is_some());
        }
        assert!(tree[10].children.is_none());
        assert!(tree[10].enabled);
        assert_eq!(
            tree[10].command,
            crate::desktop::capture_history_ui::COMMAND
        );
        for i in [4, 8] {
            assert!(tree[i].separator);
        }
        assert_eq!(tree[1].command, reference::RECYCLE);
        assert_eq!(tree[3].command, reference::CLEAR_RECYCLE);
        assert_eq!(tree[7].command, reference::CLEAR_REFERENCE);
        assert!(!tree[5].enabled); // Background indexing is incomplete; do not guess favorite status.
    }
}
