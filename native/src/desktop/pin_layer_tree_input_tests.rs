//! Exercise actual tree/EDIT windows and the application command boundary,
//! without synthesizing input on the shared desktop.
use super::*;
use crate::desktop::pin_layer_tree_paint::layout::{compute_layout, Action};
use otter_runtime::pin_layers::Edit;

unsafe fn layers(f: &Fixture) -> HWND {
    let root = open(f);
    SendMessageW(field(root, settings::TAB_LAYERS), BM_CLICK, None, None);
    dispatch(f);
    let tree = tree_view::tree_window(root).unwrap();
    assert_eq!(GetFocus(), tree, "tab handoff must focus the tree");
    tree
}

unsafe fn press(f: &Fixture, key: VIRTUAL_KEY) {
    let msg = MSG {
        hwnd: GetFocus(),
        message: WM_KEYDOWN,
        wParam: WPARAM(key.0 as usize),
        ..Default::default()
    };
    if !tool_panel::translate(&f.state, &msg) {
        DispatchMessageW(&msg);
    }
}

fn take(f: &Fixture) -> Option<DeferredLayerCommand> {
    f.state.pin_settings.borrow_mut().pending_layer_cmd.take()
}

fn insert_blank(f: &Fixture) {
    let mut c = f.state.canvas.borrow_mut();
    let stack = c
        .editor
        .scene_stack("Base")
        .unwrap()
        .edited(Edit::Blank)
        .unwrap();
    assert_eq!(stack.selected, 2);
    let plan =
        crate::editor::PreparedPinLayers::compose(c.editor.document_stamp(), stack, || false)
            .unwrap();
    assert!(c.editor.commit_pin_layers(plan));
    c.editor.select_scene_node(SceneNodeId::Layer(2));
    settings::adopt_layer_document(&f.state, c.editor.document_stamp());
}

#[test]
fn fixed_footer_routes_new_merge_and_delete_only_after_matching_release() {
    unsafe {
        let f = Fixture::new();
        f.state
            .canvas
            .borrow_mut()
            .editor
            .select_scene_node(SceneNodeId::Layer(1));
        let tree = layers(&f);
        assert_eq!(
            crate::ui_text::text_for(
                crate::ui_text::DisplayLanguage::SimplifiedChinese,
                "pin-layer-tree-root"
            ),
            "贴图"
        );
        assert_eq!(
            actions::capture_tree(&f.state)[0].label,
            crate::ui_text::text("pin-layer-tree-root")
        );
        let mut cr = RECT::default();
        GetClientRect(tree, &mut cr).unwrap();
        let layout = compute_layout(cr, GetDpiForWindow(tree));
        let point = |action: Action| {
            let r = layout.buttons[action as usize];
            pack_pt((r.left + r.right) / 2, (r.top + r.bottom) / 2)
        };
        let click = |down, up| {
            SendMessageW(
                tree,
                WM_LBUTTONDOWN,
                Some(WPARAM(MK_LBUTTON_FLAG)),
                Some(point(down)),
            );
            SendMessageW(tree, WM_LBUTTONUP, None, Some(point(up)));
            assert_eq!(GetFocus(), tree);
            assert_ne!(GetCapture(), tree);
        };
        assert_eq!(actions::footer_enabled(&f.state), [true, false, false]);
        for (down, up) in [
            (Action::New, Action::Delete),
            (Action::Merge, Action::Merge),
            (Action::Delete, Action::Delete),
        ] {
            click(down, up);
            assert!(take(&f).is_none(), "{down:?} -> {up:?}");
        }
        click(Action::New, Action::New);
        assert!(matches!(
            take(&f),
            Some(DeferredLayerCommand::LayerEdit {
                layer_id: 1,
                edit: Edit::Blank
            })
        ));
        insert_blank(&f);
        settings::refresh(&f.state);
        assert_eq!(actions::footer_enabled(&f.state), [true, true, true]);
        click(Action::Merge, Action::Merge);
        // A second input cannot replace the first command before the pump drains it.
        press(&f, VK_DELETE);
        assert!(
            matches!(take(&f), Some(DeferredLayerCommand::MergeSelected(nodes)) if nodes == [SceneNodeId::Layer(2)])
        );
        click(Action::Delete, Action::Delete);
        assert!(
            matches!(take(&f), Some(DeferredLayerCommand::DeleteNodes(nodes)) if nodes == [SceneNodeId::Layer(2)])
        );
        // Last paint still advertised Delete, but the backing selection was locked.
        f.state
            .canvas
            .borrow_mut()
            .editor
            .toggle_scene_node_locked(&SceneNodeId::Layer(2))
            .unwrap();
        click(Action::Delete, Action::Delete);
        assert!(take(&f).is_none());
    }
}

#[test]
fn arrows_follow_visible_nodes_and_delete_respects_focus_lock_and_repeat() {
    unsafe {
        let f = Fixture::new();
        insert_blank(&f);
        f.state
            .canvas
            .borrow_mut()
            .editor
            .select_scene_node(SceneNodeId::Root);
        let tree = layers(&f);
        let active = || f.state.canvas.borrow().editor.active_scene_node();
        press(&f, VK_LEFT);
        assert_eq!(actions::capture_tree(&f.state).len(), 1);
        press(&f, VK_RIGHT);
        assert_eq!(actions::capture_tree(&f.state).len(), 3);
        press(&f, VK_RIGHT);
        assert_eq!(active(), SceneNodeId::Layer(1));
        press(&f, VK_F2);
        assert_eq!(GetFocus(), tree, "cannot rename locked base");
        press(&f, VK_DELETE);
        assert!(take(&f).is_none());
        press(&f, VK_DOWN);
        assert_eq!(active(), SceneNodeId::Layer(2));
        press(&f, VK_UP);
        assert_eq!(active(), SceneNodeId::Layer(1));
        press(&f, VK_LEFT);
        assert_eq!(active(), SceneNodeId::Root);
        press(&f, VK_DOWN);
        press(&f, VK_DOWN);
        assert_eq!(active(), SceneNodeId::Layer(2));
        SendMessageW(
            tree,
            WM_KEYDOWN,
            Some(WPARAM(VK_DELETE.0 as usize)),
            Some(LPARAM(1 << 30)),
        );
        assert!(take(&f).is_none());
        press(&f, VK_DELETE);
        assert!(
            matches!(take(&f), Some(DeferredLayerCommand::DeleteNodes(nodes)) if nodes == [SceneNodeId::Layer(2)])
        );
        let _ = SetFocus(Some(f.owner.0));
        SendMessageW(tree, WM_KEYDOWN, Some(WPARAM(VK_DELETE.0 as usize)), None);
        assert!(take(&f).is_none());
    }
}

#[test]
fn f2_inline_edit_keeps_ime_escape_and_enter_local_and_rejects_stale_names() {
    unsafe {
        let f = Fixture::new();
        insert_blank(&f);
        let tree = layers(&f);
        let begin = || {
            press(&f, VK_F2);
            let edit = GetFocus();
            assert!(tree_view::is_rename_edit(edit));
            assert_eq!(GetParent(edit).unwrap(), tree);
            edit
        };
        let edit = begin();
        SetWindowTextW(edit, &HSTRING::from("草稿")).unwrap();
        SendMessageW(edit, WM_IME_STARTCOMPOSITION, None, None);
        press(&f, VK_RETURN);
        assert_eq!(GetFocus(), edit);
        assert!(take(&f).is_none(), "IME Enter must not commit a draft");
        SendMessageW(edit, WM_IME_ENDCOMPOSITION, None, None);
        press(&f, VK_ESCAPE);
        assert!(
            take(&f).is_none(),
            "Esc cancels before the panel can close and blur the edit"
        );
        assert!(!IsWindow(Some(edit)).as_bool());
        assert_eq!(GetFocus(), tree);
        assert!(IsWindowVisible(tree).as_bool());
        let edit = begin();
        for invalid in [" ".to_owned(), "层".repeat(129)] {
            SetWindowTextW(edit, &HSTRING::from(invalid.as_str())).unwrap();
            press(&f, VK_RETURN);
            assert_eq!(GetFocus(), edit);
            assert!(take(&f).is_none());
        }
        SetWindowTextW(edit, &HSTRING::from("  蒙版  ")).unwrap();
        press(&f, VK_RETURN);
        assert_eq!(GetFocus(), tree);
        assert!(!IsWindow(Some(edit)).as_bool());
        assert!(
            matches!(take(&f), Some(DeferredLayerCommand::LayerEdit { layer_id: 2, edit: Edit::Rename(name) }) if name == "蒙版")
        );
        let edit = begin();
        SetWindowTextW(edit, &HSTRING::from("stale")).unwrap();
        f.state
            .canvas
            .borrow_mut()
            .editor
            .select_scene_node(SceneNodeId::Root);
        press(&f, VK_RETURN);
        assert_eq!(GetFocus(), tree);
        assert!(take(&f).is_none());
    }
}
