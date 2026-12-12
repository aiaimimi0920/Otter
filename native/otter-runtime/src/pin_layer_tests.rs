use super::*;
use crate::{
    editor::{Editor, PreparedPinLayers, Tool},
    viewport::Point,
};

fn stack() -> LayerStack {
    LayerStack::from_base((3, 1), [0, 0, 255, 255].repeat(3).into(), "底图".into()).unwrap()
}
fn pair() -> LayerStack {
    stack()
        .adding(
            "前景".into(),
            Plane {
                offset: (1, 0),
                pixels: vec![0, 255, 0, 255].into(),
                size: (1, 1),
            },
        )
        .unwrap()
}
fn prepared(editor: &Editor, candidate: LayerStack) -> PreparedPinLayers {
    PreparedPinLayers::compose(editor.document_stamp(), candidate, || false).unwrap()
}
fn document() -> Editor {
    prepared(&Editor::default(), stack()).into_new_document()
}
#[test]
fn layer_order_opacity_hit_and_merge_use_the_same_composite() {
    let source = pair();
    let faded = source.edited(Edit::Opacity(128)).unwrap();
    assert_eq!(&faded.compose(|| false).unwrap()[4..8], &[0, 128, 127, 255]);
    assert_eq!(faded.hit((1, 0)), Some(2));
    assert_eq!(source.hit((2, 0)), Some(1));
    let hidden = source.edited(Edit::ToggleVisible).unwrap();
    assert_eq!(hidden.hit((1, 0)), Some(1));
    assert!(matches!(hidden.detached(2, true), Err(LayerError::Empty)));
    let lowered = source.edited(Edit::Lower).unwrap();
    assert_eq!(lowered.hit((1, 0)), Some(1));
    let merged = faded.edited(Edit::MergeDown).unwrap();
    assert_eq!(merged.layers.len(), 1);
    assert_eq!(
        merged.compose(|| false).unwrap(),
        faded.compose(|| false).unwrap()
    );
    assert_eq!(source.layers.len(), 2);
}
#[test]
fn rejected_changes_preserve_locked_original_and_remain_bounded() {
    let locked = pair().edited(Edit::ToggleLock).unwrap();
    for edit in [
        Edit::Delete,
        Edit::Lower,
        Edit::Opacity(1),
        Edit::Move(1, 1),
        Edit::ToggleVisible,
    ] {
        assert!(matches!(locked.edited(edit), Err(LayerError::Locked)));
    }
    assert!(matches!(
        locked.transfer(2, &stack(), (0, 0), false),
        Err(LayerError::Locked)
    ));
    let mut invalid = pair();
    invalid.layers[1].id = 1;
    assert!(invalid.validate().is_err());
    let mut full = stack();
    for _ in 1..MAX_LAYERS {
        full = full.edited(Edit::Duplicate).unwrap();
    }
    assert!(matches!(
        pair().transfer(2, &full, (0, 0), false),
        Err(LayerError::Budget)
    ));
    assert_eq!(locked.selected, 2);
    assert_eq!(locked.layers[1].offset, (1, 0));
    assert!(matches!(
        stack().edited(Edit::Delete),
        Err(LayerError::Boundary)
    ));
}
#[test]
fn private_stacks_never_escape_via_the_flat_export_snapshot() {
    let mut editor = document();
    let current = pair().edited(Edit::ToggleVisible).unwrap();
    let plan = prepared(&editor, current.clone());
    assert!(editor.commit_pin_layers(plan));
    let flat = editor.export_snapshot();
    assert!(flat.pin_layers().is_none());
    assert_eq!(
        flat.layers().unwrap().base,
        stack().compose(|| false).unwrap()
    );
    assert_eq!(
        editor.session_snapshot().pin_layers().unwrap().layers.len(),
        2
    );
    let mut restored = flat;
    assert!(restored.restore_pin_layers(pair()).is_err());
    assert!(restored.pin_layers().is_none());
    restored.restore_pin_layers(current).unwrap();
    assert!(!restored.pin_layers().unwrap().layers[1].visible);
}
#[test]
fn selection_preserves_redo_and_metadata_edits_reuse_the_composite() {
    let mut editor = prepared(&Editor::default(), pair()).into_new_document();
    let original = editor.layers().unwrap().base.clone();
    let before = editor.document_stamp();
    editor.edit_pin_metadata(Edit::Select(1)).unwrap();
    assert!(!before.matches(&editor));
    assert!(before.matches_content(&editor));
    assert!(!editor.undo());
    editor
        .edit_pin_metadata(Edit::Rename("背景".into()))
        .unwrap();
    editor.edit_pin_metadata(Edit::ToggleLock).unwrap();
    assert!(editor.pin_layers().unwrap().layers[0].locked);
    assert!(editor.edit_pin_metadata(Edit::Move(1, 0)).is_err());
    assert!(editor.undo() && editor.undo());
    assert_eq!(editor.pin_layers().unwrap().layers[0].name, "底图");
    editor.edit_pin_metadata(Edit::Select(2)).unwrap();
    assert!(editor.redo() && editor.redo());
    assert_eq!(editor.pin_layers().unwrap().layers[0].name, "背景");
    assert!(editor.layers().unwrap().base.same_storage(&original));
}
#[test]
fn layer_and_annotation_edits_share_one_history_and_reject_late_results() {
    let mut editor = document();
    let original = editor.layers().unwrap().base.clone();
    let stale = prepared(&editor, pair());
    let valid = prepared(&editor, pair());
    assert!(editor.commit_pin_layers(valid));
    assert!(!editor.commit_pin_layers(stale));
    assert_eq!(editor.pin_layers().unwrap().layers.len(), 2);
    editor.begin(Tool::Brush, Point { x: 0., y: 0. }).unwrap();
    assert!(editor.commit());
    assert!(editor.undo());
    assert!(editor.elements().is_empty());
    assert_eq!(editor.pin_layers().unwrap().layers.len(), 2);
    assert!(editor.undo());
    assert!(editor.layers().unwrap().base.same_storage(&original));
    assert_eq!(editor.pin_layers().unwrap().layers.len(), 1);
    assert!(editor.redo());
    assert_eq!(&editor.layers().unwrap().base[4..8], &[0, 255, 0, 255]);
    assert!(editor.redo());
    assert_eq!(editor.elements().len(), 1);
}
#[test]
fn move_preserves_editable_opacity_and_refuses_to_delete_clipped_content() {
    let faded = pair().edited(Edit::Opacity(128)).unwrap();
    let (_, moved) = faded.transfer(2, &stack(), (2, 0), false).unwrap();
    assert_eq!(moved.layers[1].opacity, 128);
    assert_eq!(&*moved.layers[1].pixels, &[0, 255, 0, 255]);
    assert_eq!(&moved.compose(|| false).unwrap()[8..], &[0, 128, 127, 255]);
    let mut clipped = faded;
    clipped.layers[1].size = (2, 1);
    clipped.layers[1].offset = (-1, 0);
    clipped.layers[1].pixels = vec![100, 0, 0, 255, 0, 255, 0, 255].into();
    assert!(matches!(
        clipped.transfer(2, &stack(), (0, 0), false),
        Err(LayerError::Clipped)
    ));
    let (source, copied) = clipped.transfer(2, &stack(), (0, 0), true).unwrap();
    assert!(source.is_none());
    assert_eq!(clipped.layers[1].size, (2, 1));
    assert_eq!(&*copied.layers[1].pixels, &[0, 128, 0, 128]);
}
#[test]
fn cross_window_move_is_one_transaction_or_neither_side_changes() {
    let mut a = prepared(&Editor::default(), pair()).into_new_document();
    let mut b = document();
    let (left, right) = a
        .pin_layers()
        .unwrap()
        .transfer(2, b.pin_layers().unwrap(), (2, 0), false)
        .unwrap();
    let left = left.unwrap();
    let wrong = prepared(&a, right.clone());
    let old = a.revision();
    assert!(!a.commit_pin_transfer(prepared(&a, left.clone()), &mut b, wrong));
    assert_eq!(a.revision(), old);
    let right = prepared(&b, right);
    assert!(a.commit_pin_transfer(prepared(&a, left), &mut b, right));
    assert!(!a.undo() && !b.undo());
    assert_eq!(b.pin_layers().unwrap().hit((2, 0)), Some(2));
    let change = prepared(&b, stack());
    assert!(b.commit_pin_layers(change));
    assert!(!a.step_pair(&mut b, false));
    assert!(b.undo());
    assert!(a.step_pair(&mut b, false));
    assert_eq!(b.pin_layers().unwrap().layers.len(), 1);
    assert_eq!(a.pin_layers().unwrap().layers.len(), 2);
    assert!(a.step_pair(&mut b, true));
    assert_eq!(a.pin_layers().unwrap().layers.len(), 1);
    assert_eq!(b.pin_layers().unwrap().layers.len(), 2);
}
