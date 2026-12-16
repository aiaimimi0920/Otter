//! Worker & undo contract tests for SceneTree right-click `合并图层`, `合并所有图层`, and `删除图层`.
use super::*;
use crate::{
    desktop::pin_layer_tree_actions::DeferredLayerCommand,
    editor::{scene_tree::SceneNodeId, Tool},
    stroke_style::{Color, StrokeStyle},
    viewport::Point,
};

#[test]
fn merge_selected_merge_all_including_unselected_and_delete_nodes_commit_and_undo_atomically() {
    unsafe {
        let mut scene = fixture();
        let app = &mut scene.0;
        let hwnd = app.documents[0].window.0;

        // Add 3 colored rectangle annotations under Base Layer(1): a0, a1, a2.
        let (a0, a1, a2) = {
            let mut c = app.documents[0].state.canvas.borrow_mut();
            c.editor.select_scene_node(SceneNodeId::Layer(1));
            for (x, rgb) in [
                (4.0, Color(37, 99, 235)),
                (22.0, Color(147, 51, 234)),
                (42.0, Color(16, 185, 129)),
            ] {
                c.editor
                    .set_style(StrokeStyle::default().with_color(rgb).with_fill(Some(rgb)));
                c.editor
                    .begin(Tool::Rectangle, Point { x, y: 6.0 })
                    .unwrap();
                c.editor
                    .extend(Point {
                        x: x + 10.0,
                        y: 18.0,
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

        // 1. DeleteNodes([a2]): deletes a2 and undoes in 1 step.
        execute_tree_command(
            app,
            hwnd,
            DeferredLayerCommand::DeleteNodes(vec![a2.clone()]),
        )
        .unwrap();
        assert_eq!(
            app.documents[0]
                .state
                .canvas
                .borrow()
                .editor
                .elements()
                .len(),
            2
        );
        assert!(app.documents[0].state.canvas.borrow_mut().editor.undo());
        assert_eq!(
            app.documents[0]
                .state
                .canvas
                .borrow()
                .editor
                .elements()
                .len(),
            3
        );

        // 2. MergeSelected([a0, a1]): merges ONLY a0 + a1 into a new raster layer while keeping
        // Base Layer(1), Patch Layer(2), and unselected vector a2 untouched!
        execute_tree_command(
            app,
            hwnd,
            DeferredLayerCommand::MergeSelected(vec![a0.clone(), a1.clone()]),
        )
        .unwrap();
        {
            let c = app.documents[0].state.canvas.borrow();
            assert_eq!(
                c.editor.elements().len(),
                1,
                "unselected a2 stays editable vector"
            );
            assert_eq!(
                c.editor.pin_layers().unwrap().layers.len(),
                3,
                "Base + Patch + newly merged [a0, a1] layer"
            );
        }
        assert!(app.documents[0].state.canvas.borrow_mut().editor.undo());
        {
            let c = app.documents[0].state.canvas.borrow();
            assert_eq!(c.editor.elements().len(), 3);
            assert_eq!(c.editor.pin_layers().unwrap().layers.len(), 2);
        }

        // 3. MergeAll: select ONLY a0 (leaving Base, Patch, a1, a2 unselected!) and run MergeAll:
        // flattens ALL layers and ALL annotations (selected or unselected) into 1 base layer!
        app.documents[0]
            .state
            .canvas
            .borrow_mut()
            .editor
            .select_scene_node(a0);
        execute_tree_command(app, hwnd, DeferredLayerCommand::MergeAll).unwrap();
        {
            let c = app.documents[0].state.canvas.borrow();
            assert!(c.editor.elements().is_empty(), "all annotations baked");
            let stack = c.editor.pin_layers().unwrap();
            assert_eq!(
                stack.layers.len(),
                1,
                "all layers flattened into 1 base layer"
            );
            assert_eq!(stack.layers[0].size, (96, 72));
        }
        // Single-step undo restores all 2 raster layers and all 3 vector annotations!
        assert!(app.documents[0].state.canvas.borrow_mut().editor.undo());
        {
            let c = app.documents[0].state.canvas.borrow();
            assert_eq!(c.editor.elements().len(), 3);
            assert_eq!(c.editor.pin_layers().unwrap().layers.len(), 2);
        }
    }
}
