//! Unit tests for `Rotate90Plan` and `ReframePlan`: vector anchor tracking, upright horizontal text
//! & callout invariants, magnifier offset rotation, blur realignment, and single-step `Entry::document` undo.
use super::*;
use crate::{
    blur_image::BlurImage,
    editor::{effect_rect, Lens, TextFlipMetrics, Tool},
    erase_layers::Layers,
    raster_reframe::IntRect,
    raster_rotate90::Turn90,
    text_annotation::{TextAnnotation, TextBox},
    viewport::Point,
};

fn make_marked_layers(w: u32, h: u32) -> Layers {
    let mut data = vec![240u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let off = ((y * w + x) * 4) as usize;
            if (20..36).contains(&x) && (10..22).contains(&y) {
                // Marked redaction block
                data[off..off + 4].copy_from_slice(&[0, 0, 250, 255]);
            } else if (80..92).contains(&x) && (50..60).contains(&y) {
                // Marked magnifier feature block
                data[off..off + 4].copy_from_slice(&[250, 40, 0, 255]);
            } else if x >= w - 2 {
                data[off..off + 4].copy_from_slice(&[200, 210, 220, 255]);
            } else {
                data[off..off + 4].copy_from_slice(&[30, 40, 50, 255]);
            }
        }
    }
    Layers {
        annotation_size: None,
        size: (w, h),
        base: data.into(),
        annotations: None,
    }
}

fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn add_box(ed: &mut Editor, tool: Tool, a: (f32, f32), b: (f32, f32)) {
    ed.begin(tool, pt(a.0, a.1)).unwrap();
    ed.extend(pt(b.0, b.1)).unwrap();
    assert!(ed.commit());
}

#[test]
fn rotate90_cw_tracks_redaction_callout_magnifier_and_keeps_text_upright_with_single_step_undo() {
    let layers = make_marked_layers(120, 80);
    let mut editor = Editor::with_layers(layers.clone()).unwrap();

    add_box(&mut editor, Tool::Rectangle, (10.0, 15.0), (50.0, 35.0));
    add_box(&mut editor, Tool::Triangle, (60.0, 10.0), (90.0, 30.0));

    // 2: Magnifier at [10, 40]..[50, 70] detached to sample feature center (86, 55)
    editor.begin(Tool::Magnifier, pt(10.0, 40.0)).unwrap();
    editor.extend(pt(50.0, 70.0)).unwrap();
    editor.set_draft_lens(Lens::default());
    assert!(editor.commit());
    assert!(editor.move_lens_handle(2, 0, pt(86.0, 55.0)).unwrap());

    // 3: 4-vertex effect_rect solid redaction covering [20..36, 10..22]
    editor.begin(Tool::Mosaic, pt(20.0, 10.0)).unwrap();
    editor.mark_effect_rect().unwrap();
    editor.extend(pt(36.0, 22.0)).unwrap();
    assert!(editor.commit());

    // 4: Free unboxed text
    let free = TextAnnotation::new("Note", "Segoe UI", 16.0, false).unwrap();
    editor
        .insert_text(pt(40.0, 20.0), pt(70.0, 36.0), free)
        .unwrap();

    // 5: Callout bubble pointing to (86, 55)
    let callout = TextAnnotation::new("Target", "Segoe UI", 14.0, false)
        .unwrap()
        .with_geometry(Some(TextBox::new(64.0, 6.0).unwrap()))
        .with_callout(pt(86.0, 55.0))
        .unwrap()
        .with_curve(&[pt(72.0, 48.0)])
        .unwrap();
    editor
        .insert_text(pt(50.0, 12.0), pt(114.0, 36.0), callout)
        .unwrap();

    let before_elements = editor.elements().to_vec();
    let metrics = TextFlipMetrics {
        advance_width: 30.0,
        left_inset: 0.0,
        baseline_from_top: 14.0,
        layout_height: 24.0,
    };
    let plan = editor
        .prepare_rotate90(Turn90::Clockwise, |_| Ok(metrics))
        .unwrap()
        .unwrap()
        .compute(|| false)
        .unwrap();
    assert!(editor.commit_rotate90(plan).unwrap());
    assert_eq!(editor.layers().unwrap().size, (80, 120));

    // Redacted pixel block [20..36, 10..22] rotated CW on 120x80 sits at [58..70, 20..36]
    let redact = &editor.elements()[3];
    assert!(redact.effect_rect && effect_rect::valid(&redact.points));
    let span = |f: fn(&Point) -> f32| {
        redact
            .points
            .iter()
            .map(f)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            })
    };
    assert_eq!((span(|p| p.x), span(|p| p.y)), ((58.0, 70.0), (20.0, 36.0)));
    let rot_base = &editor.layers().unwrap().base;
    assert_eq!(
        &rot_base[((25 * 80 + 62) * 4) as usize..((25 * 80 + 62) * 4 + 4) as usize],
        &[0, 0, 250, 255]
    );

    // Magnifier world source tracks T_cw(86, 55) = (80 - 55, 86) = (25, 86)
    let [lens_src, _] = editor.elements()[2].lens_handles().unwrap();
    assert!((lens_src.x - 25.0).abs() < 1e-3 && (lens_src.y - 86.0).abs() < 1e-3);
    assert_eq!(
        &rot_base[((86 * 80 + 25) * 4) as usize..((86 * 80 + 25) * 4 + 4) as usize],
        &[250, 40, 0, 255]
    );

    // Triangle rotates +90 deg while Text & Callout remain strictly horizontal (rotation == 0.0)
    assert_eq!(editor.elements()[1].rotation, 90.0);
    assert_eq!(editor.elements()[4].rotation, 0.0);
    let rot_callout = &editor.elements()[5];
    assert_eq!(rot_callout.rotation, 0.0);
    assert_eq!(
        rot_callout.points[1].x - rot_callout.points[0].x,
        before_elements[5].points[1].x - before_elements[5].points[0].x
    );
    assert_eq!(
        rot_callout.text.as_ref().unwrap().callout(),
        Some(Point { x: 25.0, y: 86.0 })
    );
    assert_eq!(
        rot_callout.text.as_ref().unwrap().curve(),
        &[Point { x: 32.0, y: 72.0 }]
    );

    // Single undo restores 120x80 rasters and all vector geometry
    assert!(editor.undo());
    assert_eq!(editor.layers().unwrap().size, (120, 80));
    assert_eq!(editor.elements().len(), before_elements.len());
    for (got, exp) in editor.elements().iter().zip(&before_elements) {
        assert_eq!(
            (got.tool, &got.points, got.rotation, &got.text, got.lens),
            (exp.tool, &exp.points, exp.rotation, &exp.text, exp.lens)
        );
    }
}

#[test]
fn mixed_inward_crop_and_outward_expand_shifts_vectors_recomputes_blur_and_undoes_in_one_step() {
    let layers = make_marked_layers(120, 80);
    let mut editor = Editor::with_layers(layers.clone()).unwrap();
    let callout = TextAnnotation::new("Margin note", "Segoe UI", 14.0, false)
        .unwrap()
        .with_geometry(Some(TextBox::new(50.0, 6.0).unwrap()))
        .with_callout(Point { x: 86.0, y: 55.0 })
        .unwrap();
    editor
        .insert_text(
            Point { x: 50.0, y: 12.0 },
            Point { x: 100.0, y: 36.0 },
            callout,
        )
        .unwrap();
    let blur = BlurImage::with_strength(120, 80, vec![128; 120 * 80 * 4].into(), 2.4).unwrap();
    editor.begin_blur(Point { x: 60.0, y: 20.0 }, blur).unwrap();
    editor.extend(Point { x: 90.0, y: 40.0 }).unwrap();
    assert!(editor.commit());

    // [L: 36, T: 0, R: 120 + 80, B: 80] -> new width = 164, height = 80, vector shift = (-36, 0)
    let rect = IntRect {
        left: 36,
        top: 0,
        right: 200,
        bottom: 80,
    };
    let plan = editor
        .prepare_reframe(rect, StripFill::Sampled)
        .unwrap()
        .unwrap();
    assert_eq!(plan.origin_delta(), (36, 0));
    let computed = plan.compute(|| false).unwrap();
    assert!(editor.commit_reframe(computed).unwrap());

    assert_eq!(editor.layers().unwrap().size, (164, 80));
    assert_eq!(editor.elements()[0].points[0], Point { x: 14.0, y: 12.0 });
    assert_eq!(
        editor.elements()[0].text.as_ref().unwrap().callout(),
        Some(Point { x: 50.0, y: 55.0 })
    );
    let next_blur = editor.elements()[1].blur.as_ref().unwrap();
    assert_eq!((next_blur.width(), next_blur.height()), (164, 80));

    // Right outward band filled with sampled right edge [200, 210, 220, 255]
    let base = &editor.layers().unwrap().base;
    assert_eq!(
        &base[((10 * 164 + 150) * 4) as usize..((10 * 164 + 150) * 4 + 4) as usize],
        &[200, 210, 220, 255]
    );

    assert!(editor.undo());
    assert_eq!(editor.layers().unwrap().size, (120, 80));
    assert!(editor.layers().unwrap().same_storage(&layers));
}

#[test]
fn fractional_crop_rotate90_multiline_text_center_and_cropped_out_reframe_pruning() {
    let mut base = vec![20u8; 32 * 32 * 4];
    let mark = ((8 * 32 + 2) * 4) as usize;
    base[mark..mark + 4].copy_from_slice(&[9, 250, 9, 255]);
    let mut editor = Editor::with_layers(Layers {
        annotation_size: None,
        size: (32, 32),
        base: base.into(),
        annotations: None,
    })
    .unwrap();
    // 0: In-crop 1x1 marker rect at [2..3, 8..9]; 1: Multi-line free text; 2: Out-of-crop rect at [24..30, 24..30]
    add_box(&mut editor, Tool::Rectangle, (2.0, 8.0), (3.0, 9.0));
    let multi = TextAnnotation::new("L1\nL2\nL3", "Segoe UI", 12.0, false).unwrap();
    editor
        .insert_text(pt(1.0, 1.0), pt(8.0, 9.0), multi)
        .unwrap();
    add_box(&mut editor, Tool::Rectangle, (24.0, 24.0), (30.0, 30.0));
    let crop_rc = crate::crop_geometry::Rect {
        x: 0.0,
        y: 0.0,
        width: 10.25,
        height: 10.25,
    };
    assert!(editor.crop_to(crop_rc).unwrap());

    // Outward reframe from a cropped document must prune the already-cropped-out [24..30] stroke.
    let exp = IntRect {
        left: 0,
        top: 0,
        right: 32,
        bottom: 32,
    };
    let reframed = editor
        .prepare_reframe(exp, StripFill::Transparent)
        .unwrap()
        .unwrap()
        .compute(|| false)
        .unwrap();
    assert!(editor.commit_reframe(reframed).unwrap());
    assert_eq!(editor.elements().len(), 2);
    assert!(editor.undo());

    // Fractional 10.25x10.25 materializes to 11x11: CW maps pixel (2,8) -> (11-1-8, 2) = (2,2) and rect [2..3,8..9] -> [2..3,2..3].
    let m = TextFlipMetrics {
        advance_width: 6.0,
        left_inset: 1.0,
        baseline_from_top: 3.0,
        layout_height: 8.0,
    };
    let rot = editor
        .prepare_rotate90(Turn90::Clockwise, |_| Ok(m))
        .unwrap()
        .unwrap()
        .compute(|| false)
        .unwrap();
    assert!(editor.commit_rotate90(rot).unwrap());
    assert_eq!(editor.layers().unwrap().size, (11, 11));
    assert_eq!(editor.elements().len(), 2);
    assert_eq!(
        editor.elements()[0].points,
        vec![Point { x: 2.0, y: 2.0 }, Point { x: 3.0, y: 3.0 }]
    );
    let px22 = ((2 * 11 + 2) * 4) as usize;
    assert_eq!(
        &editor.layers().unwrap().base[px22..px22 + 4],
        &[9, 250, 9, 255]
    );
    // Multi-line visual center was (1 + 1 + 3, 1 + 4) = (5, 5); CW on 11x11 maps (5, 5) -> (6, 5) -> new start = (6 - 4, 5 - 4) = (2, 1).
    assert_eq!(editor.elements()[1].points[0], Point { x: 2.0, y: 1.0 });
}
