//! Native HWND contract for the fixed-size Layers page, selection, Shift-drag and context menu.
use super::*;
use crate::{
    desktop::{
        pin_layer_tree_actions::{self as actions, DeferredLayerCommand},
        pin_layer_tree_view::{
            self as tree_view, MENU_COPY_TO_PIN, MENU_DELETE_LAYERS, MENU_DETACH_TO_PIN,
            MENU_MERGE_ALL_LAYERS, MENU_MERGE_LAYERS, MENU_UNLINK_SOURCE,
        },
        pin_settings as settings,
    },
    editor::{scene_tree::SceneNodeId, Tool},
    viewport::Point,
};
use windows::Win32::{Graphics::Gdi::ScreenToClient, UI::HiDpi::GetDpiForWindow};

#[test]
fn layers_viewport_clips_children_and_draft_motion_never_repaints_tree() {
    unsafe {
        let f = Fixture::new();
        let root = open(&f);
        SendMessageW(field(root, settings::TAB_LAYERS), BM_CLICK, None, None);
        dispatch(&f);
        let tree = tree_view::tree_window(root).unwrap();
        assert_ne!(
            GetWindowLongW(GetParent(tree).unwrap(), GWL_STYLE) as u32 & WS_CLIPCHILDREN.0,
            0
        );
        let _ = windows::Win32::Graphics::Gdi::UpdateWindow(tree);
        let before = tree_view::PAINTS.get();
        f.state
            .canvas
            .borrow_mut()
            .editor
            .begin(Tool::Rectangle, Point { x: 3., y: 4. })
            .unwrap();
        for x in 6..20 {
            f.state
                .canvas
                .borrow_mut()
                .editor
                .extend(Point {
                    x: x as f32,
                    y: 20.,
                })
                .unwrap();
            settings::refresh(&f.state);
            let _ = windows::Win32::Graphics::Gdi::UpdateWindow(tree);
        }
        assert_eq!(tree_view::PAINTS.get(), before);
        assert!(f.state.canvas.borrow_mut().editor.commit());
        settings::refresh(&f.state);
        let _ = windows::Win32::Graphics::Gdi::UpdateWindow(tree);
        assert!(tree_view::PAINTS.get() > before);
    }
}

#[path = "pin_settings_tab_frame_tests.rs"]
mod tab_frame;

const MK_LBUTTON_FLAG: usize = 0x0001;
const MK_SHIFT_FLAG: usize = 0x0004;
const MK_CONTROL_FLAG: usize = 0x0008;

fn pack_pt(x: i32, y: i32) -> LPARAM {
    LPARAM(((x as i16 as u16 as usize) | ((y as i16 as u16 as usize) << 16)) as isize)
}

#[test]
fn switching_between_settings_and_layers_tabs_preserves_exact_fixed_panel_dimensions_and_subtree_edit(
) {
    unsafe {
        let f = Fixture::new();
        {
            let mut c = f.state.canvas.borrow_mut();
            for x in [8.0, 22.0] {
                c.editor
                    .begin(Tool::Rectangle, Point { x, y: 8.0 })
                    .unwrap();
                c.editor
                    .extend(Point {
                        x: x + 10.0,
                        y: 18.0,
                    })
                    .unwrap();
                assert!(c.editor.commit());
            }
            c.editor.select_scene_node(SceneNodeId::Root);
        }

        let window = open(&f);
        let mut settings_rect = RECT::default();
        GetWindowRect(window, &mut settings_rect).unwrap();

        // Switch to Tab 2 (Layers) via the actual Row-1 tab button.
        SendMessageW(field(window, settings::TAB_LAYERS), BM_CLICK, None, None);
        dispatch(&f);
        assert_eq!(f.state.pin_settings.borrow().tab, settings::Tab::Layers);

        let mut layers_rect = RECT::default();
        GetWindowRect(window, &mut layers_rect).unwrap();
        assert_eq!(
            (
                layers_rect.right - layers_rect.left,
                layers_rect.bottom - layers_rect.top
            ),
            (
                settings_rect.right - settings_rect.left,
                settings_rect.bottom - settings_rect.top
            ),
            "left panel outer width and height must stay strictly locked across tab switch"
        );

        // Verify the Layers surface spans 100% of the PropertyPanel viewport width & bottom (zero sub-window inset).
        let tree = tree_view::tree_window(window).unwrap();
        for hwnd in [window, tree] {
            assert!(crate::desktop::file_drop::target::registered(hwnd));
            assert!(f.state.pin_settings.borrow().contains_panel(hwnd));
        }
        let viewport = GetParent(tree).unwrap();
        assert_ne!(
            GetWindowLongW(viewport, GWL_STYLE) as u32 & WS_CLIPCHILDREN.0,
            0
        );
        let mut vp_cr = RECT::default();
        let mut tree_wr = RECT::default();
        GetClientRect(viewport, &mut vp_cr).unwrap();
        GetWindowRect(tree, &mut tree_wr).unwrap();
        let mut tl = POINT {
            x: tree_wr.left,
            y: tree_wr.top,
        };
        let mut br = POINT {
            x: tree_wr.right,
            y: tree_wr.bottom,
        };
        let _ = ScreenToClient(viewport, &mut tl);
        let _ = ScreenToClient(viewport, &mut br);
        assert_eq!(tl.x, 0, "full-panel tree must flush left to viewport 0");
        assert_eq!(
            br.x, vp_cr.right,
            "full-panel tree must flush right to viewport width"
        );
        assert_eq!(
            br.y, vp_cr.bottom,
            "full-panel tree must flush bottom to viewport height"
        );

        // Entering Layers selects the whole root subtree without a dedicated Layer Edit button.
        assert!(f.state.canvas.borrow().selection_enabled);
        {
            let c = f.state.canvas.borrow();
            assert_eq!(c.tool, Tool::Select);
            assert_eq!(c.selected_indices(), vec![0, 1]);
            let (rot, scale, opacity) = crate::desktop::transform_handle_layout::all_positions(&c);
            assert!(rot.is_some() && scale.is_some() && opacity.is_some());
        }

        // Switch back to Tab 1 (常用 / Common) and verify outer dimensions remain locked and controls return.
        assert_eq!(
            crate::ui_text::text_for(
                crate::ui_text::DisplayLanguage::SimplifiedChinese,
                "pin-tab-settings"
            ),
            "常用"
        );
        SendMessageW(field(window, settings::TAB_SETTINGS), BM_CLICK, None, None);
        dispatch(&f);
        assert_eq!(f.state.pin_settings.borrow().tab, settings::Tab::Settings);
        let mut back_rect = RECT::default();
        GetWindowRect(window, &mut back_rect).unwrap();
        assert_eq!(back_rect, settings_rect);
        assert!(IsWindowVisible(field(window, settings::WIDTH)).as_bool());
    }
}

#[test]
fn hwnd_dragging_unselected_node_row_reorders_and_reparents_without_reentrant_borrow_crash() {
    unsafe {
        let f = Fixture::new();
        let (first_id, second_id) = {
            let mut c = f.state.canvas.borrow_mut();
            c.editor.select_scene_node(SceneNodeId::Root);
            for x in [6.0, 24.0] {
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
            let first = SceneNodeId::Annotation(c.editor.elements()[0].annotation_id().to_owned());
            let second = SceneNodeId::Annotation(c.editor.elements()[1].annotation_id().to_owned());
            // Select Root so clicking an unselected child row exercises the exact reentrant refresh path.
            c.editor.select_scene_node(SceneNodeId::Root);
            (first, second)
        };

        let window = open(&f);
        SendMessageW(field(window, settings::TAB_LAYERS), BM_CLICK, None, None);
        dispatch(&f);
        let tree = tree_view::tree_window(window).unwrap();
        let mut cr = RECT::default();
        GetClientRect(tree, &mut cr).unwrap();
        let dpi = GetDpiForWindow(tree).max(96);
        let layout = crate::desktop::pin_layer_tree_paint::layout::compute_layout(cr, dpi);

        // STATIC without SS_NOTIFY would return HTTRANSPARENT (-1) unless WM_NCHITTEST is explicitly handled.
        assert_eq!(
            SendMessageW(
                tree,
                WM_NCHITTEST,
                None,
                Some(pack_pt(layout.tree.left + 8, layout.tree.bottom - 4)),
            ),
            LRESULT(HTCLIENT as isize),
            "tree HWND must return HTCLIENT so real cursor clicks and drags never pass through"
        );

        // Root, base, first, second. Drag the first annotation into the second.
        let x_mid = (layout.tree.left + layout.tree.right) / 2;
        let row2_y = layout.tree.top + layout.row_h * 2 + layout.row_h / 2;
        let row1_y = layout.tree.top + layout.row_h * 3 + layout.row_h / 2;

        SendMessageW(
            tree,
            WM_LBUTTONDOWN,
            Some(WPARAM(MK_LBUTTON_FLAG)),
            Some(pack_pt(x_mid, row2_y)),
        );
        SendMessageW(
            tree,
            WM_MOUSEMOVE,
            Some(WPARAM(MK_LBUTTON_FLAG)),
            Some(pack_pt(x_mid, row1_y)),
        );
        assert!(f.state.canvas.borrow().layer_preview.is_some());
        SendMessageW(
            tree,
            WM_LBUTTONUP,
            Some(WPARAM(0)),
            Some(pack_pt(x_mid, row1_y)),
        );
        assert!(f.state.canvas.borrow().layer_preview.is_none());
        assert_eq!(f.state.canvas.borrow().editor.active_scene_node(), first_id);

        let rows = f
            .state
            .canvas
            .borrow_mut()
            .editor
            .flatten_scene_rows("Pin", "Base");
        let moved = rows.iter().find(|r| r.id == first_id).unwrap();
        assert_eq!(
            moved.parent,
            Some(second_id.clone()),
            "WM_LBUTTONDOWN -> WM_MOUSEMOVE -> WM_LBUTTONUP must reparent without ReleaseCapture losing drop_hint"
        );

        // After reparenting, the second annotation occupies row 2.
        let row1_y = row2_y;
        let eye_x = layout.tree.right - crate::desktop::pin_layer_tree_paint::layout::px(24, dpi);
        SendMessageW(
            tree,
            WM_LBUTTONDOWN,
            Some(WPARAM(MK_LBUTTON_FLAG)),
            Some(pack_pt(eye_x, row1_y)),
        );
        SendMessageW(
            tree,
            WM_LBUTTONUP,
            Some(WPARAM(0)),
            Some(pack_pt(eye_x, row1_y)),
        );
        assert!(!f
            .state
            .canvas
            .borrow()
            .editor
            .node_effective_visible(&second_id));
    }
}

#[test]
fn clicking_raster_row_auto_enters_edit_mode_exposing_three_cyan_handles_and_canvas_move_drag() {
    unsafe {
        let f = Fixture::new();
        {
            let mut c = f.state.canvas.borrow_mut();
            c.select_tool(Tool::Pan);
            c.selection_enabled = false;
            c.editor.select_scene_node(SceneNodeId::Root);
        }

        let window = open(&f);
        SendMessageW(field(window, settings::TAB_LAYERS), BM_CLICK, None, None);
        dispatch(&f);
        let tree = tree_view::tree_window(window).unwrap();
        let mut cr = RECT::default();
        GetClientRect(tree, &mut cr).unwrap();
        let dpi = GetDpiForWindow(tree).max(96);
        let layout = crate::desktop::pin_layer_tree_paint::layout::compute_layout(cr, dpi);
        assert_eq!(
            layout.tree.bottom,
            layout.buttons[0].top - crate::desktop::pin_layer_tree_paint::layout::px(8, dpi)
        );
        assert_eq!(
            layout.buttons[0].bottom,
            cr.bottom - crate::desktop::pin_layer_tree_paint::layout::px(4, dpi)
        );

        // Row [1] (`原图`) starts locked by default to prevent accidental canvas drag: clicking it
        // selects the row in the tree without arming canvas layer transform (`pin_move_ready` stays true).
        let row1_y = layout.tree.top + layout.row_h + layout.row_h / 2;
        let row1_pt = pack_pt((layout.tree.left + layout.tree.right) / 2, row1_y);
        SendMessageW(
            tree,
            WM_LBUTTONDOWN,
            Some(WPARAM(MK_LBUTTON_FLAG)),
            Some(row1_pt),
        );
        SendMessageW(tree, WM_LBUTTONUP, Some(WPARAM(0)), Some(row1_pt));
        {
            let c = f.state.canvas.borrow();
            assert!(c.editor.node_own_locked(&SceneNodeId::Layer(1)));
            assert!(!c.layer_tree_edit);
            assert!(c.pin_move_ready());
        }

        // Clicking the padlock icon on Row [1] unlocks `原图` and immediately arms 3-handle canvas edit.
        let lock_pt = pack_pt(
            layout.tree.right - crate::desktop::pin_layer_tree_paint::layout::px(8, dpi),
            row1_y,
        );
        SendMessageW(
            tree,
            WM_LBUTTONDOWN,
            Some(WPARAM(MK_LBUTTON_FLAG)),
            Some(lock_pt),
        );
        SendMessageW(tree, WM_LBUTTONUP, Some(WPARAM(0)), Some(lock_pt));

        {
            let mut c = f.state.canvas.borrow_mut();
            assert_eq!(c.tool, Tool::Select);
            assert!(c.selection_enabled);
            assert!(
                c.layer_tree_edit,
                "clicking a raster Layer row must immediately enable canvas layer transform"
            );
            assert!(
                !c.pin_move_ready(),
                "Pin canvas must return HTCLIENT (not HTCAPTION) so dragging moves the layer rather than the outer window"
            );
            let (rot, scale, opacity) = crate::desktop::transform_handle_layout::all_positions(&c);
            assert!(rot.is_some() && scale.is_some() && opacity.is_some());

            let view = c.viewport;
            let client = |x: f32, y: f32| Point {
                x: view.origin.x + x * view.scale,
                y: view.origin.y + y * view.scale,
            };
            assert!(c.pointer_down(client(10., 10.)));
            assert!(matches!(
                c.layer_canvas_drag,
                Some(crate::desktop::pin_layer_canvas_drag::Gesture::Move { .. })
            ));
            assert!(c.pointer_move(client(25., 18.)));
            let scene = c.layer_preview.as_ref().unwrap();
            assert_eq!(scene.editor.pin_layers().unwrap().layers[0].offset, (15, 8));
            assert_eq!(scene.editor.pin_layers().unwrap().layers[0].opacity, 166);
            assert!(c.editor.pin_layers().is_none());
            assert!(c.pointer_up(client(25., 18.)));
            assert!(c.layer_preview.is_none());
            let pending = c.layer_edit_pending.take();
            assert!(
                matches!(
                    pending,
                    Some((1, otter_runtime::pin_layers::Edit::Move(15, 8)))
                ),
                "image-space move: {pending:?}"
            );
        }
    }
}

#[path = "pin_layer_tree_input_tests.rs"]
mod input_tests;
#[path = "pin_layer_tree_menu_tests.rs"]
mod menu_tests;
