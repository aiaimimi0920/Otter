//! Coordinates refer to the committed PNG, not window pixels or old source coordinates.
use super::*;
use crate::{
    crop_geometry::Rect,
    text_annotation::{TextAnnotation, TextBox},
};

fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

#[test]
fn ai_bundle_only_describes_in_frame_labels_and_maps_both_kinds_of_leader() {
    let mut editor = Editor::with_layers(crate::erase_layers::Layers {
        size: (400, 300),
        base: vec![255; 400 * 300 * 4].into(),
        annotation_size: None,
        annotations: None,
    })
    .unwrap();
    editor
        .begin_serial(point(90., 90.), 10., "Arial", None)
        .unwrap();
    editor.extend(point(120., 90.)).unwrap();
    assert!(editor.commit());
    editor.rotate(0, 90.).unwrap();
    let note = TextAnnotation::new("往右移 8px", "Arial", 12., false)
        .unwrap()
        .with_geometry(TextBox::new(72., 1.))
        .with_callout(point(150., 140.))
        .unwrap();
    editor
        .insert_text(point(136., 68.), point(72., 30.), note)
        .unwrap()
        .unwrap();
    editor
        .insert_serial(point(44., 40.), 9., "Arial")
        .unwrap()
        .unwrap();
    assert!(editor
        .crop_to(Rect {
            x: 40.,
            y: 30.,
            width: 200.,
            height: 140.
        })
        .unwrap());
    let map = Projection::new(&editor, (200, 140));
    let labels: Vec<_> = editor
        .elements()
        .iter()
        .filter_map(|s| map.label(s, MAX_LABEL_BYTES))
        .collect();
    assert_eq!(labels.len(), 2);
    assert_eq!(labels[0].kind, "badge");
    assert_eq!(labels[0].text, "1");
    assert_eq!(labels[0].target, [50., 90.]);
    assert_eq!(labels[1].kind, "callout");
    assert_eq!(labels[1].text, "往右移 8px");
    assert_eq!(labels[1].target, [110., 110.]);
    assert_eq!(labels[1].corners[0], [96., 38.]);
    assert!(map.label(&editor.elements()[1], 3).is_none());
}
