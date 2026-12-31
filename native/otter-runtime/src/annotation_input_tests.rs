//! Replay the same document-space inputs without a window, renderer, or keyboard.
use super::*;
use crate::{blur_image::BlurImage, erase_layers::Layers};

fn p(x: f32, y: f32) -> Point {
    Point { x, y }
}

#[test]
fn presses_reject_outside_points_but_moves_clip_and_keep_the_shape_direction() {
    let mut editor = Editor::default();
    let profiles = ToolProfiles::default();
    let size = p(100., 80.);
    for invalid in [p(f32::NAN, 0.), p(0., f32::INFINITY)] {
        assert!(Sample::image(&editor, size, invalid, true).is_none());
    }
    assert!(Sample::image(&editor, size, p(-1., 40.), false).is_none());
    assert_eq!(
        Sample::image(&editor, size, size, false).unwrap().point(),
        size
    );
    let motion = Sample::image(&editor, size, p(130., 70.), true).unwrap();
    assert_eq!(motion.point(), p(100., 70.));
    editor.set_style(editor.style().with_corner_radius(10.).unwrap());
    assert!(begin(
        &mut editor,
        &profiles,
        Surface::Image(None),
        Tool::Rectangle,
        p(80., 40.),
        0.
    )
    .unwrap());
    assert!(motion
        .extend(&mut editor, &profiles, true, true, 1.)
        .unwrap());
    let draft = editor.draft().unwrap();
    assert_eq!(draft.tool, Tool::RoundedRectangle);
    assert_eq!(draft.points, [p(80., 40.), p(100., 60.)]);
    assert!(editor.cancel());
    assert!(!motion
        .extend(&mut editor, &profiles, false, false, 2.)
        .unwrap());
    assert!(!editor.commit());
    assert!(!editor.undo());
}

#[test]
fn board_and_image_share_constraints_but_respect_arrow_and_fill_rules() {
    let profiles = ToolProfiles::default();
    for (label, surface, expected, fill) in [
        (
            "board",
            Surface::Board,
            Tool::Arrow,
            Some(Color(18, 22, 29)),
        ),
        ("image", Surface::Image(None), Tool::Line, None),
    ] {
        let mut editor = Editor::default();
        editor.set_style(editor.style().with_arrow(true).with_fill(None));
        let start = p(30., 30.);
        assert!(
            begin(&mut editor, &profiles, surface, Tool::Line, start, 0.).unwrap(),
            "{label}"
        );
        let end = p(65., 55.);
        let sample = match surface {
            Surface::Image(_) => Sample::image(&editor, p(100., 80.), end, true).unwrap(),
            Surface::Board => Sample::board(end),
        };
        assert!(
            sample
                .extend(&mut editor, &profiles, false, true, 1.)
                .unwrap(),
            "{label}"
        );
        assert!(editor.commit(), "{label}");
        assert_eq!(editor.elements()[0].tool, expected, "{label}");
        assert_eq!(editor.elements()[0].points, [start, p(70., 60.)], "{label}");
        assert!(
            begin(&mut editor, &profiles, surface, Tool::Serial, start, 2.).unwrap(),
            "{label}"
        );
        assert!(editor.commit(), "{label}");
        let badge = &editor.elements()[1];
        assert_eq!(badge.fill, fill, "{label}");
        assert_eq!(badge.text.as_ref().unwrap().content(), "1", "{label}");
        assert_eq!(editor.elements().len(), 2, "{label}");
        assert!(editor.undo(), "{label}");
        assert_eq!(editor.serial_count(), 0, "{label}");
    }
}

#[test]
fn missing_ocr_keeps_manual_rectangles_and_board_masks_are_solid() {
    let mut profiles = ToolProfiles::default();
    profiles.effect_rect = true;
    for (name, surface, solid) in [
        ("image", Surface::Image(None), false),
        ("board", Surface::Board, true),
    ] {
        let mut editor = Editor::default();
        let start = p(15., 20.);
        assert!(
            begin(&mut editor, &profiles, surface, Tool::Mosaic, start, 0.).unwrap(),
            "{name}"
        );
        let bad = serde_json::json!({"sourceWidth": 100, "sourceHeight":80,
            "textBlocks":[{"left":15,"top":20,"width":999,"height":10}]});
        let geometry = redaction_snap::SnapGeometry::from_payload(&bad);
        assert!(geometry.is_none());
        let frame = Bounds::image(&editor, p(100., 80.));
        assert!(
            redaction_snap::Gesture::begin(&mut editor, geometry.as_ref(), frame, start).is_none()
        );
        assert!(editor.draft().unwrap().effect_rect);
        let end = p(60., 70.);
        let motion = match surface {
            Surface::Image(_) => Sample::image(&editor, p(100., 80.), end, true).unwrap(),
            Surface::Board => Sample::board(end),
        };
        assert!(motion
            .extend(&mut editor, &profiles, false, false, 1.)
            .unwrap());
        assert!(editor.commit(), "{name}");
        let stroke = &editor.elements()[0];
        assert!(stroke.effect_rect, "{name}");
        assert_eq!(stroke.solid_mask, solid.then_some(stroke.color), "{name}");
        assert_eq!(
            stroke.points,
            [start, p(60., 20.), end, p(15., 70.)],
            "{name}"
        );
        assert!(editor.undo());
        assert!(editor.elements().is_empty());
        assert!(!editor.undo());
    }
}

#[test]
fn snapped_mask_can_start_in_whitespace_and_finish_without_ocr_hits() {
    let geom = redaction_snap::SnapGeometry::from_payload(&serde_json::json!({
        "sourceWidth": 100, "sourceHeight": 80,
        "textBlocks":[{"left":60,"top":50,"width":20,"height":10}]
    }))
    .unwrap();
    let mut editor = Editor::default();
    let start = p(5., 5.);
    assert!(begin(
        &mut editor,
        &ToolProfiles::default(),
        Surface::Image(None),
        Tool::Mosaic,
        start,
        0.
    )
    .unwrap());
    let frame = Bounds::image(&editor, p(100., 80.));
    let gesture = redaction_snap::Gesture::begin(&mut editor, Some(&geom), frame, start).unwrap();
    assert!(gesture.update(&mut editor, p(25., 35.)));
    assert!(editor.commit());
    assert_eq!(editor.elements().len(), 1);
    assert_eq!(
        editor.elements()[0].points,
        [start, p(25., 5.), p(25., 35.), p(5., 35.)]
    );
    assert!(editor.undo());
    assert!(!editor.undo());
}

#[test]
fn board_brush_submode_commits_a_freehand_highlighter_path() {
    let mut editor = Editor::default();
    let mut profiles = ToolProfiles::default();
    profiles.toggle_brush_highlighter();
    let start = p(10., 10.);
    assert!(begin(
        &mut editor,
        &profiles,
        Surface::Board,
        Tool::Brush,
        start,
        0.
    )
    .unwrap());
    assert_eq!(editor.draft().unwrap().tool, Tool::Highlighter);
    let end = p(80., 30.);
    assert!(Sample::board(end)
        .extend(&mut editor, &profiles, false, false, 5.)
        .unwrap());
    assert!(editor.commit());
    assert_eq!(editor.elements()[0].points, [start, end]);
}

#[test]
fn blur_requires_matching_storage_and_strength_before_starting_a_draft() {
    let layers = || Layers {
        annotation_size: None,
        size: (12, 8),
        base: vec![255; 12 * 8 * 4].into(),
        annotations: None,
    };
    let source = layers();
    let mut editor = Editor::with_layers(source.clone()).unwrap();
    let mut profiles = ToolProfiles::default();
    profiles.effect_rect = true;
    let blur = BlurImage::new(12, 8, vec![255; 12 * 8 * 4].into(), 8).unwrap();
    let mut ready = (
        layers(),
        blur,
        editor.annotation_frame(),
        editor.raster_base_projection(),
    );
    let start = p(1., 2.);
    let revision = editor.revision();
    for surface in [
        Surface::Board,
        Surface::Image(None),
        Surface::Image(Some(&ready)),
    ] {
        assert!(!begin(&mut editor, &profiles, surface, Tool::Blur, start, 0.).unwrap());
        assert!(editor.draft().is_none());
    }
    ready.0 = source;
    assert!(profiles.set_blur_strength(16.));
    assert!(!begin(
        &mut editor,
        &profiles,
        Surface::Image(Some(&ready)),
        Tool::Blur,
        start,
        0.
    )
    .unwrap());
    assert_eq!(editor.revision(), revision);
    assert!(!editor.undo());
    assert!(profiles.set_blur_strength(8.));
    assert!(begin(
        &mut editor,
        &profiles,
        Surface::Image(Some(&ready)),
        Tool::Blur,
        start,
        0.
    )
    .unwrap());
    let stroke = editor.draft().unwrap();
    assert!(stroke.effect_rect);
    assert!(stroke
        .blur
        .as_ref()
        .unwrap()
        .pixels()
        .same_storage(ready.1.pixels()));
}
