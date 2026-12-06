//! External sources consume no undo entries, but all old raster history must follow new baselines; never sacrifice local layers for synchronization success.
use super::*;
use crate::erase_layers::{Layers, Mode};
fn document() -> Editor {
    Editor::with_layers(Layers {
        size: (8, 4),
        base: vec![255; 128].into(),
        annotations: Some(vec![128; 128].into()),
        annotation_size: None,
    })
    .unwrap()
}
#[test]
fn projection_sync_source_rebases_current_and_redo_raster_preserving_vectors_crop_and_layers() {
    let mut editor = document();
    editor.begin(Tool::Brush, Point { x: 1.0, y: 1.0 }).unwrap();
    assert!(editor.commit());
    let source = editor.layers().unwrap().clone();
    let annotations = source
        .erase(
            Mode::RasterAnnotations,
            &[Point { x: 1.0, y: 1.0 }],
            4.0,
            || false,
        )
        .unwrap();
    assert!(editor
        .replace_layers(editor.revision(), &source, annotations.clone())
        .unwrap());
    assert!(editor
        .crop_to(crate::crop_geometry::Rect {
            x: 1.0,
            y: 0.0,
            width: 4.0,
            height: 3.0
        })
        .unwrap());
    let crop = editor.crop_view();
    assert!(editor.undo()); // redo also contains the original base image.
    let base: crate::pixels::Pixels = vec![32; 128].into();
    assert!(editor.replace_source(base.clone()));
    assert_eq!(editor.elements().len(), 1);
    assert_eq!(editor.elements()[0].points[0], Point { x: 1.0, y: 1.0 });
    assert!(editor.layers().unwrap().base.same_storage(&base));
    assert!(editor
        .layers()
        .unwrap()
        .annotations
        .as_ref()
        .unwrap()
        .same_storage(annotations.annotations.as_ref().unwrap()));
    assert!(editor.redo());
    assert_eq!(editor.crop_view(), crop);
    for _ in 0..3 {
        assert!(editor.undo());
        assert!(editor.layers().unwrap().base.same_storage(&base));
    }
    for _ in 0..3 {
        assert!(editor.redo());
        assert!(editor.layers().unwrap().base.same_storage(&base));
    }
    assert!(!editor.redo());
}
#[test]
fn projection_sync_source_refuses_destructive_history_without_dropping_content_or_undo() {
    let mut editor = document();
    let old = editor.layers().unwrap().clone();
    let erased = old
        .erase(Mode::Content, &[Point { x: 2.0, y: 2.0 }], 4.0, || false)
        .unwrap();
    assert!(editor.replace_layers(0, &old, erased.clone()).unwrap());
    assert!(!editor.replace_source(vec![32; 128].into()));
    assert!(editor.layers().unwrap().same_storage(&erased));
    assert!(editor.undo());
    assert!(!editor.source_replaceable()); // redo still contains destructive layers.
    assert!(editor.redo());
    assert!(editor.layers().unwrap().same_storage(&erased));
}
#[test]
fn projection_sync_source_rejects_blur_stored_by_annotation_replacement() {
    let mut blurred = document();
    let blur = crate::blur_image::BlurImage::new(8, 4, vec![64; 128].into(), 8).unwrap();
    assert!(blurred.begin_blur(Point { x: 1.0, y: 1.0 }, blur).unwrap());
    assert!(blurred.commit());
    let mut editor = document();
    let empty = Editor::default();
    for source in [&blurred, &empty] {
        assert!(editor
            .prepare_annotation_replacement(source)
            .unwrap()
            .apply(&mut editor)
            .unwrap());
    }
    assert!(editor.elements().is_empty());
    let old = editor.layers().unwrap().base.clone();
    let stamp = editor.document_stamp();
    assert!(!editor.replace_source(vec![32; 128].into()));
    assert!(!editor
        .prepare_annotation_replacement(&empty)
        .unwrap()
        .apply_rebased(&mut editor, Some(vec![32; 128].into()))
        .unwrap());
    assert!(stamp.matches(&editor));
    assert!(editor.layers().unwrap().base.same_storage(&old));
    assert!(editor.undo());
    assert!(editor.elements()[0].blur.is_some());
    assert!(editor.undo());
    assert!(editor.elements().is_empty());
    // The first replacement now holds the blur on the redo side.
    assert!(!editor.source_replaceable());
    assert!(editor.redo());
    assert!(editor.elements()[0].blur.is_some());
    assert!(editor.redo());
    assert!(editor.elements().is_empty());
    assert!(editor.layers().unwrap().base.same_storage(&old));
}

#[test]
fn projection_sync_source_rejects_draft_and_wrong_size_atomically() {
    let mut editor = document();
    let old = editor.layers().unwrap().clone();
    assert!(!editor.replace_source(vec![0; 4].into()));
    editor.begin(Tool::Brush, Point { x: 1.0, y: 1.0 }).unwrap();
    assert!(!editor.replace_source(vec![0; 128].into()));
    assert!(editor.layers().unwrap().same_storage(&old));
    assert!(editor.draft().is_some());
}
