//! Real private-desktop HWNDs; clipboard sequence receipts are injected, never
//! mutate the interactive user's clipboard or synthesize physical input.
use super::*;
use crate::{
    desktop::pin_layer_tree_actions as actions,
    editor::{scene_tree::SceneNodeId as Node, Tool},
    viewport::Point,
};

fn with_pins(test: impl FnOnce(&mut Application, HWND, HWND) + Send + 'static) {
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let mut f = fixture();
        let a = f.0.documents[0].window.0;
        let b = f.0.documents[1].window.0;
        test(&mut f.0, a, b);
    })
}

#[path = "pin_layer_round2_tests.rs"]
mod round2;

fn annotate(s: &State) -> Node {
    let mut c = s.canvas.borrow_mut();
    let e = &mut c.editor;
    e.select_scene_node(Node::Layer(2));
    e.begin(Tool::Rectangle, Point { x: 12., y: 15. }).unwrap();
    e.extend(Point { x: 26., y: 21. }).unwrap();
    assert!(e.commit());
    Node::Annotation(e.elements().last().unwrap().annotation_id().into())
}

#[test]
fn blank_exposes_a_renameable_primary_row_without_reparenting_annotations() {
    with_pins(|app, a, _| unsafe {
        let s = &app.documents[0].state;
        let child = annotate(s);
        actions::select_node_modified(a, s, child.clone(), false, false);
        actions::enqueue_layer_edit(a, s, 2, Edit::Rename("Patch renamed".into()));
        app.process_layer_history();
        let s = &app.documents[0].state;
        {
            let mut c = s.canvas.borrow_mut();
            assert_eq!(
                c.editor.pin_layers().unwrap().layers[1].name,
                "Patch renamed"
            );
            assert_eq!(c.editor.active_scene_node(), child);
            assert_eq!(c.selected_indices(), [0]);
            assert!(c.editor.toggle_scene_expanded(&Node::Root));
        }
        actions::enqueue_layer_edit(a, s, 2, Edit::Blank);
        app.process_layer_history();
        let s = &app.documents[0].state;
        let rows = actions::capture_tree(s);
        assert!(rows.iter().any(|r| {
            r.id == Node::Layer(3) && r.primary_selected && r.selected && !r.effective_locked
        }));
        assert!(rows
            .iter()
            .any(|r| r.id == child && r.parent == Some(Node::Layer(2))));
        {
            let c = s.canvas.borrow();
            assert_eq!(c.editor.pin_layers().unwrap().layers.len(), 3);
            assert_eq!(c.editor.selected_scene_nodes(), [Node::Layer(3)]);
            assert_eq!(c.editor.paste_parent(), Node::Layer(3));
        }
        actions::enqueue_layer_edit(a, s, 3, Edit::Rename("蒙版".into()));
        app.process_layer_history();
        let mut c = app.documents[0].state.canvas.borrow_mut();
        let e = &mut c.editor;
        assert_eq!(e.pin_layers().unwrap().layers[2].name, "蒙版");
        assert!(e.undo());
        assert_eq!(e.pin_layers().unwrap().layers[2].name, "#3");
        assert!(e.undo());
        assert_eq!(e.pin_layers().unwrap().layers.len(), 2);
        assert_eq!(e.active_scene_node(), child);
    })
}

#[test]
fn blank_worker_result_preserves_an_annotation_selected_in_flight() {
    with_pins(|app, a, _| unsafe {
        let doc = &app.documents[0];
        let child = annotate(&doc.state);
        let frozen = Frozen::capture_layers_preserving_vectors(doc).unwrap();
        let stack = frozen.stack.edited(Edit::Blank).unwrap();
        let plan = Prepared::compose(frozen.stamp, stack, || false).unwrap();
        let previous = {
            let c = doc.state.canvas.borrow();
            (
                c.editor.active_scene_node(),
                c.editor.selected_scene_nodes(),
            )
        };
        actions::select_node_modified(a, &doc.state, child.clone(), false, false);
        apply_preserving_annotations(app, a, plan, Some(previous)).unwrap();
        let c = doc.state.canvas.borrow();
        assert_eq!(c.editor.pin_layers().unwrap().layers.len(), 3);
        assert_eq!(c.editor.active_scene_node(), child);
        assert_eq!(c.editor.selected_scene_nodes(), [child]);
        assert_eq!(c.selected_indices(), [0]);
    })
}

#[test]
fn modified_click_enters_edit_and_batch_preview_matches_commit() {
    with_pins(|app, a, _| unsafe {
        let s = &app.documents[0].state;
        annotate(s);
        {
            let mut c = s.canvas.borrow_mut();
            c.select_tool(Tool::Pan);
            c.selection_enabled = false;
        }
        actions::select_node_modified(a, s, Node::Layer(1), true, false);
        assert_eq!(
            s.canvas.borrow_mut().editor.selected_unlocked_layer_ids(),
            [2],
            "default-locked base layer `原图` must not enter batch move until unlocked"
        );
        actions::toggle_lock(a, s, &Node::Layer(1));
        {
            let mut c = s.canvas.borrow_mut();
            assert!(c.selection_enabled && c.tool == Tool::Select);
            assert_eq!(c.selected_indices(), [0]);
            c.layer_tree_edit = true;
            let bounds =
                crate::desktop::pin_layer_canvas_drag::active_layer_preview_bounds(&c).unwrap();
            assert_eq!(bounds.low, Point { x: 0., y: 0. });
            assert_eq!(bounds.high, Point { x: 96., y: 72. });
        }
        actions::enqueue_layer_edit(a, s, 1, Edit::Move(5, 2));
        app.process_layer_history();
        let mut c = app.documents[0].state.canvas.borrow_mut();
        assert!(c
            .editor
            .pin_layers()
            .unwrap()
            .layers
            .iter()
            .map(|l| l.offset)
            .eq([(5, 2), (16, 15)]));
        assert_eq!(c.editor.elements()[0].points[0], Point { x: 17., y: 17. });
        assert!(c.editor.undo());
        assert_eq!(c.editor.elements()[0].points[0], Point { x: 12., y: 15. });
        assert_eq!(c.editor.pin_layers().unwrap().layers[1].offset, (11, 13));
    })
}

#[test]
fn chained_links_reject_indirect_cycles_and_retire_deleted_targets() {
    with_pins(|app, a, b| unsafe {
        payload::extract(app, a, &[Node::Layer(2)], false).unwrap();
        let c = app.documents[2].window.0;
        link_pin_into_target_pin(app, b, c, None).unwrap();
        link_pin_into_target_pin(app, a, b, None).unwrap();
        assert!(link_pin_into_target_pin(app, c, a, None).is_err());
        let pixels = |app: &Application| {
            app.documents[2]
                .state
                .canvas
                .borrow()
                .editor
                .pin_layers()
                .unwrap()
                .layers[1]
                .pixels
                .clone()
        };
        let old = pixels(app);
        annotate(&app.documents[0].state);
        app.process_layer_history();
        assert_ne!(pixels(app), old);
        execute_tree_command(
            app,
            b,
            actions::DeferredLayerCommand::LayerEdit {
                layer_id: 2,
                edit: Edit::Delete,
            },
        )
        .unwrap();
        app.process_layer_history();
        assert!(app.documents[0].state.source_link_color.get().is_none());
        assert!(app.documents[1]
            .state
            .linked_target_layers
            .borrow()
            .is_empty());
        assert!(app.documents[1].state.source_link_color.get().is_some());
        DestroyWindow(c).unwrap();
        app.process_layer_history();
        assert!(app.documents[1].state.source_link_color.get().is_none());
    })
}

#[test]
fn editable_clipboard_receipt_preserves_subtrees_fresh_ids_and_single_undo() {
    with_pins(|app, a, b| unsafe {
        let source = &app.documents[0].state;
        let child = annotate(source);
        let stamp = source.canvas.borrow().editor.document_stamp();
        payload::copy_with_publisher(app, a, &[Node::Layer(2), child.clone()], |formats| {
            assert!(formats.png.starts_with(b"\x89PNG\r\n\x1a\n"));
            assert_eq!(formats.dibv5.len(), 124 + 96 * 72 * 4);
            assert_eq!(&formats.dibv5[124..128], &[0; 4]);
            Ok(crate::desktop::clipboard::Attempt::Finished(Some(17)))
        })
        .unwrap();
        let cache = app.documents[1].state.editable_clipboard.clone();
        let payload = cache.borrow_mut().matching_layers(17).unwrap();
        assert!(cache.borrow_mut().matching_layers(18).is_none());
        assert!(cache.borrow_mut().matching_layers(17).is_none());
        paste_layer_payload_into_pin(app, b, &payload, None).unwrap();
        assert_eq!(app.documents.len(), 2);
        assert!(stamp.matches(&document(app, a).unwrap().state.canvas.borrow().editor));
        {
            let mut c = app.documents[1].state.canvas.borrow_mut();
            let e = &mut c.editor;
            let stack = e.pin_layers().unwrap();
            assert_eq!(stack.layers.len(), 2);
            let added = stack.layers.last().unwrap();
            assert_eq!((added.name.as_str(), added.offset), ("Patch", (11, 13)));
            assert_eq!(e.selected_scene_nodes(), [Node::Layer(added.id)]);
            assert_eq!(e.elements().len(), 1);
            let new = Node::Annotation(e.elements()[0].annotation_id().into());
            assert_ne!(child, new);
            let parent = e.active_scene_node();
            assert_eq!(
                e.flatten_scene_rows("root", "base")
                    .into_iter()
                    .find(|r| r.id == new)
                    .unwrap()
                    .parent,
                Some(parent)
            );
            assert!(e.undo());
            assert!(e.pin_layers().is_none() && e.elements().is_empty());
            assert!(e.redo());
            assert_eq!(e.elements().len(), 1);
        }
        paste_layer_payload_into_pin(app, a, &payload, None).unwrap();
        let c = app.documents[0].state.canvas.borrow();
        assert_eq!(c.editor.pin_layers().unwrap().selected, 3);
        assert_eq!(c.editor.elements().len(), 2);
    })
}

#[test]
fn extract_copy_detach_boundary_and_paired_history() {
    with_pins(|app, a, _| unsafe {
        let child = annotate(&app.documents[0].state);
        let s = &app.documents[0].state;
        let before = s.canvas.borrow().editor.document_stamp();
        assert!(actions::menu_availability(s).can_detach_to_pin);
        assert!(payload::extract(app, a, &[Node::Root], true).is_err());
        assert_eq!(app.documents.len(), 2);
        payload::extract(app, a, &[child], false).unwrap();
        assert_eq!(app.documents.len(), 3);
        assert!(before.matches(&app.documents[0].state.canvas.borrow().editor));
        {
            let c = app.documents[2].state.canvas.borrow();
            assert_eq!(c.editor.elements().len(), 1);
            assert!(c.editor.layers().unwrap().base.iter().all(|v| *v == 0));
        }
        payload::extract(app, a, &[Node::Layer(2)], true).unwrap();
        assert_eq!(app.documents.len(), 4);
        for (index, n) in [(0, 0), (3, 1)] {
            let c = app.documents[index].state.canvas.borrow();
            assert_eq!(c.editor.pin_layers().unwrap().layers.len(), 1);
            assert_eq!(c.editor.elements().len(), n);
        }
        history::step(app, a, false).unwrap();
        assert_eq!(app.documents.len(), 3);
        assert_eq!(
            app.documents[0]
                .state
                .canvas
                .borrow()
                .editor
                .elements()
                .len(),
            1
        );
        history::step(app, a, true).unwrap();
        assert_eq!(app.documents.len(), 4);
        assert_eq!(
            app.documents[3]
                .state
                .canvas
                .borrow()
                .editor
                .elements()
                .len(),
            1
        );
    })
}

#[test]
fn selected_drop_and_whole_pin_copy_preserve_source_and_use_target_pixels() {
    with_pins(|app, a, b| unsafe {
        let pt = over_target(app);
        assert_eq!(resolve_pin_drop_target(app, a, pt), Some((b, true)));
        assert_eq!(resolve_pin_drop_target(app, b, pt), None);
        let stamp = app.documents[0]
            .state
            .canvas
            .borrow()
            .editor
            .document_stamp();
        actions::enqueue_shift_drag_layers_to_point(
            a,
            &app.documents[0].state,
            vec![Node::Layer(2)],
            pt,
        );
        app.process_layer_history();
        assert_image(app, 1, 2, TARGET, true);
        copy_pin_into_target_pin(app, a, b, None).unwrap();
        assert!(stamp.matches(&app.documents[0].state.canvas.borrow().editor));
        let c = app.documents[1].state.canvas.borrow();
        let layers = &c.editor.pin_layers().unwrap().layers;
        assert_eq!(layers.len(), 4);
        assert_eq!(layers[2].offset, (0, 0));
        assert_eq!(layers[3].offset, (11, 13));
        assert_eq!(
            c.editor.selected_scene_nodes(),
            [Node::Layer(3), Node::Layer(4)]
        );
    })
}

#[test]
fn linked_source_propagates_settled_edits_undo_and_unlinks_without_pixel_loss() {
    with_pins(|app, a, b| unsafe {
        link_pin_into_target_pin(app, a, b, None).unwrap();
        assert!(link_pin_into_target_pin(app, b, a, None).is_err());
        assert!(link_pin_into_target_pin(app, b, b, None).is_err());
        let color = app.documents[0].state.source_link_color.get().unwrap();
        let rows = actions::capture_tree(&app.documents[1].state);
        assert!(rows
            .iter()
            .any(|r| r.is_link_target && r.link_color == Some(color)));
        let pixels = |app: &Application| {
            app.documents[1]
                .state
                .canvas
                .borrow()
                .editor
                .pin_layers()
                .unwrap()
                .layers[1]
                .pixels
                .clone()
        };
        let original = pixels(app);
        execute_tree_command(
            app,
            b,
            actions::DeferredLayerCommand::LayerEdit {
                layer_id: 2,
                edit: Edit::Opacity(94),
            },
        )
        .unwrap();
        annotate(&app.documents[0].state);
        app.process_layer_history();
        assert_ne!(pixels(app), original);
        assert!(app.documents[0].state.canvas.borrow_mut().editor.undo());
        app.process_layer_history();
        assert_eq!(pixels(app), original);
        assert_eq!(
            app.documents[1]
                .state
                .canvas
                .borrow()
                .editor
                .pin_layers()
                .unwrap()
                .layers[1]
                .opacity,
            94
        );
        actions::enqueue_unlink_source_or_selected(b, &app.documents[1].state);
        app.process_layer_history();
        assert_eq!(app.documents[0].state.source_link_color.get(), None);
        assert!(app.documents[1]
            .state
            .linked_target_layers
            .borrow()
            .is_empty());
        assert!(app.documents[0].state.canvas.borrow_mut().editor.redo());
        app.process_layer_history();
        {
            let c = app.documents[1].state.canvas.borrow();
            let layers = &c.editor.pin_layers().unwrap().layers;
            assert_eq!(layers.len(), 3);
            assert!(layers[1..].iter().all(|l| !l.locked && l.opacity == 94));
            assert_eq!(layers[2].name, "Patch");
            assert!(c.editor.elements().is_empty());
        }
        link_pin_into_target_pin(app, a, b, None).unwrap();
        unlink_for_pin_or_layers(app, a, None).unwrap();
        assert!(!actions::has_any_source_links(&app.documents[0].state));
        assert!(app.documents[1]
            .state
            .linked_target_layers
            .borrow()
            .is_empty());
    })
}

#[test]
fn file_import_keeps_batch_order_and_rejects_partial_decode() {
    with_pins(|app, _, b| unsafe {
        let file =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/branding/32x32.png");
        let s = &app.documents[1].state;
        let stamp = s.canvas.borrow().editor.document_stamp();
        assert!(payload::import(
            app,
            b,
            vec![file.clone(), file.with_extension("absent")],
            None
        )
        .is_err());
        assert!(stamp.matches(&app.documents[1].state.canvas.borrow().editor));
        payload::import(app, b, vec![file.clone(), file], None).unwrap();
        let mut c = app.documents[1].state.canvas.borrow_mut();
        let stack = c.editor.pin_layers().unwrap();
        assert_eq!(stack.layers.len(), 3);
        assert_eq!(stack.layers[1].name, "32x32");
        assert_eq!(stack.layers[2].offset, (32, 20));
        assert_eq!(
            c.editor.selected_scene_nodes(),
            [Node::Layer(2), Node::Layer(3)]
        );
        assert!(c.editor.undo());
        assert!(c.editor.pin_layers().is_none());
    })
}
