use super::*;
use crate::{editor::Tool, erase_layers::Layers, pin_layers::LayerStack, viewport::Point};

#[test]
fn preorder_pipes_and_interleaving_follow_sibling_subtrees() {
    use crate::editor::scene_tree::PaintItem;
    use SceneNodeId::*;
    let mut e = layered_editor();
    e.select_scene_node(Layer(1));
    e.begin(Tool::Brush, Point { x: 3., y: 4. }).unwrap();
    assert!(e.commit());
    let a = Annotation(e.elements()[0].annotation_id().into());
    let rows = e.flatten_scene_rows("root", "base");
    assert_eq!(
        rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>(),
        [Root, Layer(1), a.clone(), Layer(2)]
    );
    assert_eq!(rows[2].ancestor_pipes, 2);
    assert!(matches!(
        e.scene_paint_order().unwrap().as_slice(),
        [
            PaintItem::Raster(..),
            PaintItem::Stroke(0),
            PaintItem::Raster(..)
        ]
    ));
    for (zone, order) in [
        (DropZone::Before, [2, 1]),
        (DropZone::After, [1, 2]),
        (DropZone::Inside, [1, 2]),
    ] {
        assert!(e.move_scene_node(&Layer(2), &Layer(1), zone).unwrap());
        assert_eq!(e.back_to_front_layer_ids(), order);
        let rows = e.flatten_scene_rows("", "");
        assert_eq!(
            rows.iter().find(|r| r.id == a).unwrap().ancestor_pipes,
            if zone == DropZone::After { 2 } else { 0 }
        );
    }
}

#[test]
fn explicit_paste_parent_expands_and_undo_redo_is_atomic() {
    use crate::editor::PreparedPinLayers;
    use SceneNodeId::*;
    for selected in [None, Some(Root), Some(Layer(1)), Some(Layer(2))] {
        let mut e = layered_editor();
        let p = e.capture_scene_payload(&[Layer(2)], "base").unwrap();
        if let Some(n) = selected.clone() {
            e.select_scene_node(n.clone());
            e.toggle_scene_expanded(&n);
        }
        let parent = e.paste_parent();
        assert_eq!(parent, selected.unwrap_or(Root));
        let mut candidate = e.session_snapshot();
        let mut stack = candidate.scene_stack("base").unwrap();
        p.append_into(&mut candidate, &mut stack, (0, 0), parent.clone())
            .unwrap();
        // The scene, not the incoming storage order, determines the composite.
        stack.layers.reverse();
        let plan =
            PreparedPinLayers::scene(e.document_stamp(), candidate, stack, || false).unwrap();
        assert!(e.commit_pin_layers(plan));
        let installed = e.pin_layers().unwrap();
        assert_eq!(
            installed.layers.iter().map(|l| l.id).collect::<Vec<_>>(),
            e.back_to_front_layer_ids()
        );
        assert_eq!(
            &installed.compose(|| false).unwrap()[..],
            &e.layers().unwrap().base[..]
        );
        let rows = e.flatten_scene_rows("", "");
        let new = rows.iter().find(|r| r.id == Layer(3)).unwrap();
        assert_eq!(new.parent, Some(parent.clone()));
        assert!(new.is_last_sibling);
        assert!(e.undo());
        assert!(!e.scene_node_exists(&Layer(3)));
        assert_eq!(e.paste_parent(), parent);
        assert!(e.redo());
        assert!(e.scene_node_exists(&Layer(3)));
    }
}

fn layered_editor() -> Editor {
    let base =
        LayerStack::from_base((64, 64), vec![255; 64 * 64 * 4].into(), "底图".into()).unwrap();
    let plane = crate::layer_raster::Plane {
        size: (64, 64),
        offset: (0, 0),
        pixels: vec![200; 64 * 64 * 4].into(),
    };
    let stack = base.adding("图层 A".into(), plane).unwrap();
    crate::editor::PreparedPinLayers::compose(Editor::default().document_stamp(), stack, || false)
        .unwrap()
        .into_new_document()
}

#[test]
fn ranges_keep_anchor_toggle_root_and_prune_removed_nodes() {
    use SceneNodeId::*;
    let mut e = layered_editor();
    e.begin(Tool::Brush, Point { x: 1., y: 2. }).unwrap();
    assert!(e.commit());
    let a = Annotation(e.elements()[0].annotation_id().into());
    let order = [Root, Layer(2), a.clone(), Layer(1)];
    e.select_scene_node(Root);
    e.select_scene_node_modified(Layer(2), true, false, &order);
    assert_eq!(e.selected_scene_nodes(), [Layer(2)]);
    e.select_scene_node_modified(Layer(1), false, true, &order);
    assert_eq!(e.selected_scene_nodes(), order[1..]);
    assert_eq!(e.selected_subtree_element_indices(), [0]);
    assert_eq!(e.selected_unlocked_layer_ids(), [1, 2]);
    let rows = e.flatten_scene_rows("root", "base");
    assert_eq!(rows.iter().filter(|r| r.selected).count(), 3);
    assert!(rows[1].primary_selected);
    e.select_scene_node_modified(a.clone(), false, true, &order);
    assert_eq!(e.selected_scene_nodes(), order[1..3]);
    assert!(e.undo());
    e.reconcile_scene_tree();
    assert_eq!(e.selected_scene_nodes(), [Layer(2)]);
    e.select_scene_node_modified(Layer(2), true, false, &order);
    assert_eq!(e.selected_scene_nodes(), [Layer(2)]);
    e.select_scene_node_modified(Layer(1), true, false, &order);
    e.toggle_scene_node_locked(&Layer(1)).unwrap();
    assert_eq!(e.selected_unlocked_layer_ids(), [2]);
}

#[test]
fn batch_rasters_and_vectors_undo_together() {
    use crate::{editor::PreparedPinLayers as Prepared, pin_layers::Edit};
    let mut e = layered_editor();
    e.begin(Tool::Brush, Point { x: 3., y: 5. }).unwrap();
    assert!(e.commit());
    e.select_scene_node_modified(SceneNodeId::Layer(1), true, false, &[]);
    for edit in [Edit::Move(3, 4), Edit::Opacity(128)] {
        let p = Prepared::batch(
            e.document_stamp(),
            e.session_snapshot(),
            &[1, 2],
            edit.clone(),
            "base",
            || false,
        )
        .unwrap();
        assert!(e.commit_pin_layers(p));
        for l in &e.pin_layers().unwrap().layers {
            match edit {
                Edit::Move(..) => assert_eq!(l.offset, (3, 4)),
                _ => assert_eq!(l.opacity, 128),
            }
        }
        if matches!(edit, Edit::Move(..)) {
            assert_eq!(e.elements()[0].points[0], Point { x: 6., y: 9. });
        } else {
            assert!((e.elements()[0].opacity - 128. / 255.).abs() < 0.001);
        }
        assert!(e.undo());
        assert_eq!(e.elements()[0].points[0], Point { x: 3., y: 5. });
        assert_eq!(e.elements()[0].opacity, 1.);
        assert!(e
            .pin_layers()
            .unwrap()
            .layers
            .iter()
            .all(|l| l.offset == (0, 0) && l.opacity == 255));
    }
}

#[test]
fn child_annotations_mount_under_selected_layer_or_root_and_inherit_visibility() {
    let mut editor = layered_editor();
    assert!(
        editor.select_scene_node(SceneNodeId::Layer(2))
            || editor.active_scene_node() == SceneNodeId::Layer(2)
    );

    editor
        .begin(Tool::Rectangle, Point { x: 4.0, y: 4.0 })
        .unwrap();
    editor.extend(Point { x: 24.0, y: 24.0 }).unwrap();
    assert!(editor.commit());
    let child_id = editor.elements()[0].annotation_id().to_owned();

    editor.select_scene_node(SceneNodeId::Root);
    editor.begin(Tool::Arrow, Point { x: 8.0, y: 8.0 }).unwrap();
    editor.extend(Point { x: 32.0, y: 32.0 }).unwrap();
    assert!(editor.commit());

    assert_eq!(
        editor.subtree_element_indices(&SceneNodeId::Layer(2)),
        vec![0]
    );
    assert_eq!(
        editor.subtree_element_indices(&SceneNodeId::Root),
        vec![0, 1]
    );

    let child_node = SceneNodeId::Annotation(child_id);
    assert!(editor.toggle_scene_node_visible(&child_node).unwrap());
    assert!(!editor.element_effective_visible(0));
    assert!(editor.element_effective_visible(1));
    assert!(editor.undo());
    assert!(editor.element_effective_visible(0));
}

#[test]
fn three_zone_drag_reorders_z_order_reparents_and_rejects_cycles() {
    let mut editor = Editor::with_layers(Layers {
        size: (64, 64),
        base: vec![255; 64 * 64 * 4].into(),
        annotations: None,
        annotation_size: None,
    })
    .unwrap();
    for x in [4.0, 20.0] {
        editor.begin(Tool::Rectangle, Point { x, y: 4.0 }).unwrap();
        editor
            .extend(Point {
                x: x + 10.0,
                y: 14.0,
            })
            .unwrap();
        assert!(editor.commit());
    }
    let first_id = editor.elements()[0].annotation_id().to_owned();
    let second_id = editor.elements()[1].annotation_id().to_owned();
    let n1 = SceneNodeId::Annotation(first_id.clone());
    let n2 = SceneNodeId::Annotation(second_id.clone());

    assert!(editor.move_scene_node(&n1, &n2, DropZone::Before).unwrap());
    assert_eq!(editor.elements()[0].annotation_id(), first_id);
    assert!(editor.move_scene_node(&n1, &n2, DropZone::After).unwrap());
    assert_eq!(editor.elements()[1].annotation_id(), first_id);

    assert!(editor.move_scene_node(&n2, &n1, DropZone::Inside).unwrap());
    assert!(!editor.move_scene_node(&n1, &n2, DropZone::Inside).unwrap());
    assert_eq!(editor.subtree_element_indices(&n1).len(), 2);

    assert!(editor
        .move_scene_node(&n2, &SceneNodeId::Root, DropZone::Inside)
        .unwrap());
}
