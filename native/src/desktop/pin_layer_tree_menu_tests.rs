//! Slim right-click layer menu, Ctrl/Shift multi-selection, and cross-Pin Shift-drag HWND tests.
use super::*;

unsafe fn check_live_tree(f: &Fixture, window: HWND, tree: HWND, bounds: RECT) {
    use crate::desktop::{modal_bitmap_fixture as fixture, modal_shell::aa::mix, strip_theme};
    use neuro_mini_ui::theme::{Feedback, Graphite, Preference};
    use windows::Win32::Graphics::Gdi::UpdateWindow;

    let selected = f.state.canvas.borrow().editor.selected_scene_nodes();
    strip_theme::publish(Preference::Dark);
    let _ = UpdateWindow(tree);
    for (mode, theme, suffix) in [
        (Preference::Light, Graphite::Light, "light"),
        (Preference::Dark, Graphite::Dark, "dark"),
    ] {
        let paints = tree_view::PAINTS.get();
        strip_theme::publish(mode);
        let _ = UpdateWindow(tree);
        assert!(tree_view::PAINTS.get() > paints, "{suffix}: stale tree");
        assert_eq!(tree_view::tree_window(window), Some(tree));
        assert_eq!(
            f.state.canvas.borrow().editor.selected_scene_nodes(),
            selected
        );
        let (r, rgb) = fixture::client_rgb(tree);
        assert_eq!(r, bounds);
        let c = theme.colors();
        let has_fill = |color: u32| {
            rgb.chunks_exact(3)
                .filter(|p| *p == &color.to_be_bytes()[1..])
                .count()
                >= r.right as usize
        };
        assert!(has_fill(c.panel), "{suffix}: panel");
        assert!(has_fill(0x232d21), "{suffix}: missing primary selection");
        let ink = Feedback::Info.mark();
        assert!(
            has_fill(mix(c.panel, ink, 11, 100)) || has_fill(mix(c.panel, ink, 17, 100)),
            "{suffix}: missing secondary selection {ink:06x}"
        );
        if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
            fixture::save(&dir, &format!("layers-tree-{suffix}"), c.panel, r, &rgb);
        }
    }
}

#[test]
fn ctrl_shift_multiselect_right_click_menu_and_cross_pin_shift_drag_dispatch_all_selected_rows() {
    unsafe {
        let _language = crate::desktop::modal_bitmap_fixture::access_language();
        let f = Fixture::new();
        let (a0, a1, a2) = {
            let mut c = f.state.canvas.borrow_mut();
            c.editor.select_scene_node(SceneNodeId::Layer(1));
            for x in [4.0, 18.0, 32.0] {
                c.editor
                    .begin(Tool::Rectangle, Point { x, y: 8.0 })
                    .unwrap();
                c.editor
                    .extend(Point {
                        x: x + 8.0,
                        y: 16.0,
                    })
                    .unwrap();
                assert!(c.editor.commit());
            }
            let e = c.editor.elements();
            (
                SceneNodeId::Annotation(e[0].annotation_id().to_owned()),
                SceneNodeId::Annotation(e[1].annotation_id().to_owned()),
                SceneNodeId::Annotation(e[2].annotation_id().to_owned()),
            )
        };

        let window = open(&f);
        SendMessageW(field(window, settings::TAB_LAYERS), BM_CLICK, None, None);
        dispatch(&f);
        let tree = tree_view::tree_window(window).unwrap();
        let mut cr = RECT::default();
        GetClientRect(tree, &mut cr).unwrap();
        let dpi = GetDpiForWindow(tree).max(96);
        let layout = crate::desktop::pin_layer_tree_paint::layout::compute_layout(cr, dpi);
        let x_mid = (layout.tree.left + layout.tree.right) / 2;
        let row_y = |idx: i32| layout.tree.top + layout.row_h * idx + layout.row_h / 2;

        // Visible rows: Root, base, a0, a1, a2.
        SendMessageW(
            tree,
            WM_LBUTTONDOWN,
            Some(WPARAM(MK_LBUTTON_FLAG)),
            Some(pack_pt(x_mid, row_y(2))),
        );
        SendMessageW(
            tree,
            WM_LBUTTONUP,
            Some(WPARAM(0)),
            Some(pack_pt(x_mid, row_y(2))),
        );
        SendMessageW(
            tree,
            WM_LBUTTONDOWN,
            Some(WPARAM(MK_LBUTTON_FLAG | MK_SHIFT_FLAG)),
            Some(pack_pt(x_mid, row_y(4))),
        );
        SendMessageW(
            tree,
            WM_LBUTTONUP,
            Some(WPARAM(MK_SHIFT_FLAG)),
            Some(pack_pt(x_mid, row_y(4))),
        );
        assert_eq!(
            f.state.canvas.borrow().editor.selected_scene_nodes(),
            vec![a0.clone(), a1.clone(), a2.clone()]
        );

        // Ctrl+Click row [3] (a1) toggles it off -> [a0, a2] remain selected.
        SendMessageW(
            tree,
            WM_LBUTTONDOWN,
            Some(WPARAM(MK_LBUTTON_FLAG | MK_CONTROL_FLAG)),
            Some(pack_pt(x_mid, row_y(3))),
        );
        SendMessageW(
            tree,
            WM_LBUTTONUP,
            Some(WPARAM(MK_CONTROL_FLAG)),
            Some(pack_pt(x_mid, row_y(3))),
        );
        assert_eq!(
            f.state.canvas.borrow().editor.selected_scene_nodes(),
            vec![a0.clone(), a2.clone()]
        );

        check_live_tree(&f, window, tree, cr);

        // Right-clicking an already-selected row preserves the multi-selection.
        SendMessageW(
            tree,
            WM_RBUTTONDOWN,
            Some(WPARAM(0)),
            Some(pack_pt(x_mid, row_y(2))),
        );
        assert_eq!(
            f.state.canvas.borrow().editor.selected_scene_nodes(),
            vec![a0.clone(), a2.clone()]
        );
        let avail = actions::menu_availability(&f.state);
        assert!(
            avail.can_detach_to_pin
                && avail.can_copy_to_pin
                && avail.can_merge_layers
                && avail.can_merge_all
                && avail.can_delete_layers
                && !avail.can_unlink
        );
        let slim = crate::native_menu::cascade::Cascade::test_open_slim(
            f.owner.0,
            tree_view::menu_items_for_test(avail).unwrap(),
            POINT { x: 120, y: 120 },
        )
        .unwrap();
        let mut menu_wr = RECT::default();
        GetWindowRect(slim.test_root().unwrap(), &mut menu_wr).unwrap();
        assert!(
            menu_wr.right - menu_wr.left
                < crate::desktop::pin_layer_tree_paint::layout::px(180, dpi),
            "slim layer menu width must be compact (<180 DIP), got {}px at {dpi} DPI",
            menu_wr.right - menu_wr.left
        );
        drop(slim);

        tree_view::dispatch_menu_command_for_test(tree, MENU_DETACH_TO_PIN);
        assert!(matches!(
            f.state.pin_settings.borrow_mut().pending_layer_cmd.take(),
            Some(DeferredLayerCommand::ExtractNodes { ref nodes, remove_source: true })
                if nodes == &vec![a0.clone(), a2.clone()]
        ));
        tree_view::dispatch_menu_command_for_test(tree, MENU_COPY_TO_PIN);
        assert!(matches!(
            f.state.pin_settings.borrow_mut().pending_layer_cmd.take(),
            Some(DeferredLayerCommand::ExtractNodes { ref nodes, remove_source: false })
                if nodes == &vec![a0.clone(), a2.clone()]
        ));
        tree_view::dispatch_menu_command_for_test(tree, MENU_MERGE_LAYERS);
        assert!(matches!(
            f.state.pin_settings.borrow_mut().pending_layer_cmd.take(),
            Some(DeferredLayerCommand::MergeSelected(ref nodes))
                if nodes == &vec![a0.clone(), a2.clone()]
        ));
        tree_view::dispatch_menu_command_for_test(tree, MENU_MERGE_ALL_LAYERS);
        assert!(matches!(
            f.state.pin_settings.borrow_mut().pending_layer_cmd.take(),
            Some(DeferredLayerCommand::MergeAll)
        ));
        tree_view::dispatch_menu_command_for_test(tree, MENU_DELETE_LAYERS);
        assert!(matches!(
            f.state.pin_settings.borrow_mut().pending_layer_cmd.take(),
            Some(DeferredLayerCommand::DeleteNodes(ref nodes))
                if nodes == &vec![a0.clone(), a2.clone()]
        ));

        // Shift+Drag starting on already-selected row [2] and releasing outside tree client rect
        // preserves [a0, a2] without collapsing on mouse-down and enqueues DropNodes!
        SendMessageW(
            tree,
            WM_LBUTTONDOWN,
            Some(WPARAM(MK_LBUTTON_FLAG | MK_SHIFT_FLAG)),
            Some(pack_pt(x_mid, row_y(2))),
        );
        SendMessageW(
            tree,
            WM_MOUSEMOVE,
            Some(WPARAM(MK_LBUTTON_FLAG | MK_SHIFT_FLAG)),
            Some(pack_pt(cr.right + 80, row_y(2))),
        );
        SendMessageW(
            tree,
            WM_LBUTTONUP,
            Some(WPARAM(MK_SHIFT_FLAG)),
            Some(pack_pt(cr.right + 80, row_y(2))),
        );
        assert!(matches!(
            f.state.pin_settings.borrow_mut().pending_layer_cmd.take(),
            Some(DeferredLayerCommand::DropNodes(ref nodes, _))
                if nodes == &vec![a0.clone(), a2.clone()]
        ));

        // Source-link menu availability and Unlink dispatch when Pin is marked as a Source Pin.
        f.state.source_link_color.set(Some(0x38bdf8));
        assert!(actions::menu_availability(&f.state).can_unlink);
        tree_view::dispatch_menu_command_for_test(tree, MENU_UNLINK_SOURCE);
        assert!(matches!(
            f.state.pin_settings.borrow_mut().pending_layer_cmd.take(),
            Some(DeferredLayerCommand::Unlink(None))
        ));
    }
}
