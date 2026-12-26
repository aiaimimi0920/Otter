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
fn masked_and_trimmed_text_is_not_recoverable_from_bundle_json() {
    use otter_core::ai_vision_optimize::{Transform, TrimRect};
    let image = Image {
        width: 400,
        height: 300,
        pixels: vec![255; 400 * 300 * 4].into(),
    };
    let state = State::new(None, false).unwrap();
    let mut editor = Editor::with_layers(crate::erase_layers::Layers {
        size: (400, 300),
        base: image.pixels.clone(),
        annotation_size: None,
        annotations: None,
    })
    .unwrap();
    for (text, x, y) in [
        ("hidden", 40., 50.),
        ("visible", 220., 140.),
        ("clipped", 120., 210.),
    ] {
        let note = TextAnnotation::new(text, "Arial", 12., false)
            .unwrap()
            .with_geometry(TextBox::new(80., 1.));
        editor
            .insert_text(point(x, y), point(80., 25.), note)
            .unwrap()
            .unwrap();
    }
    assert!(editor
        .redact_rectangles(&[(point(30., 40.), point(130., 90.))])
        .unwrap());
    let context = Context::capture(&state, &image, &editor.export_snapshot(), false, 96).unwrap();
    let mut t = Transform::identity(400, 300);
    let raw = context.publish("test.png", &t).unwrap();
    assert!(!raw.contains("hidden"));
    assert!(raw.contains("visible") && raw.contains("clipped"));
    t.trim = TrimRect {
        x: 150,
        y: 100,
        width: 200,
        height: 150,
    };
    t.output_size = [100, 75];
    t.solid_margin_trimmed = true;
    let json = context.publish("test.png", &t).unwrap();
    let data: Value = serde_json::from_str(&json).unwrap();
    let details = &data["details"];
    assert_eq!(details["omittedLabels"], 2);
    assert_eq!(details["annotations"].as_array().unwrap().len(), 1);
    assert_eq!(details["annotations"][0]["text"], "visible");
    assert!(!json.contains("hidden") && !json.contains("clipped"));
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
