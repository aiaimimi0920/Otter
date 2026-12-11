//! Unit tests for StripCut/StripInsert vector coordinate tracking, blur recomputation, CropView convergence, and Undo/Redo.
use super::*;
use crate::{
    blur::BlurError,
    blur_image::BlurImage,
    crop_geometry::Rect,
    erase_layers::Layers,
    raster_strip::Axis,
    text_annotation::{TextAnnotation, TextBox},
    viewport::Point,
};

fn solid_editor(w: u32, h: u32, bgra: [u8; 4]) -> Editor {
    Editor::with_layers(Layers {
        annotation_size: None,
        size: (w, h),
        base: bgra.repeat((w * h) as usize).into(),
        annotations: None,
    })
    .unwrap()
}

fn p(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn apply_strip(editor: &mut Editor, op: StripOp) {
    let plan = editor
        .prepare_strip(op)
        .unwrap()
        .unwrap()
        .compute(|| false)
        .unwrap();
    assert!(editor.commit_strip(plan).unwrap());
}

#[test]
fn strip_cut_and_insert_track_vectors_callout_tip_lens_and_blur_dimensions() {
    let mut editor = solid_editor(100, 100, [0xFB, 0xF7, 0xF4, 0xFF]);
    // 0: Red rectangle BEFORE strip [y=5..20]
    editor.begin(Tool::Rectangle, p(10.0, 5.0)).unwrap();
    editor.extend(p(30.0, 20.0)).unwrap();
    assert!(editor.commit());
    // 1: Serial badge INSIDE cut [y=35..45]
    editor
        .insert_serial(p(20.0, 40.0), 5.0, "Segoe UI")
        .unwrap();
    // 2: Text box AFTER strip [y=70..90]
    let text = TextAnnotation::new("Footer", "Segoe UI", 14.0, false).unwrap();
    editor
        .insert_text(p(10.0, 70.0), p(40.0, 20.0), text)
        .unwrap();
    // 3: Straddling callout: box BEFORE [y=10..25], tip AFTER (50, 80), curve waypoint at (45, 72)
    let callout = TextAnnotation::new("Note", "Segoe UI", 14.0, false)
        .unwrap()
        .with_geometry(TextBox::new(40.0, 4.0))
        .with_callout(p(50.0, 80.0))
        .unwrap()
        .with_curve(&[p(45.0, 72.0)])
        .unwrap();
    editor
        .insert_text(p(5.0, 10.0), p(40.0, 15.0), callout)
        .unwrap();
    // 4: Tool::Blur block AFTER strip [y=65..85]
    let blur = BlurImage::with_strength(100, 100, vec![128; 100 * 100 * 4].into(), 3.0).unwrap();
    editor.begin_blur(p(60.0, 65.0), blur).unwrap();
    editor.mark_effect_rect().unwrap();
    editor.extend(p(85.0, 85.0)).unwrap();
    assert!(editor.commit());
    // 5: Magnifier with target AFTER [y=70..90] and detached source BEFORE (20, 15)
    editor.begin(Tool::Magnifier, p(70.0, 70.0)).unwrap();
    editor.extend(p(90.0, 90.0)).unwrap();
    assert!(editor.commit());
    assert!(editor.move_lens_handle(5, 0, p(20.0, 15.0)).unwrap());

    // Execute horizontal StripCut [30..50) (delta = 20)
    apply_strip(
        &mut editor,
        StripOp::Cut {
            axis: Axis::Horizontal,
            start: 30,
            end: 50,
            seam_hint: false,
        },
    );
    assert_eq!(editor.layers().unwrap().size, (100, 80));
    // Serial badge inside [30..50) was removed -> 5 elements remain.
    assert_eq!(editor.elements().len(), 5);
    // 0: Rect before stays at y=5..20
    assert_eq!(
        editor.elements()[0].points,
        vec![p(10.0, 5.0), p(30.0, 20.0)]
    );
    // 1: Text box after shifted by -20 -> y=50..70
    assert_eq!(
        editor.elements()[1].points,
        vec![p(10.0, 50.0), p(50.0, 70.0)]
    );
    // 2: Callout box stays at y=10..25 while tip shifts 80 -> 60 and curve 72 -> 52!
    let co = editor.elements()[2].text.as_ref().unwrap();
    assert_eq!(co.geometry().unwrap().min_height(), 0.0);
    assert_eq!(
        editor.elements()[2].points,
        vec![p(5.0, 10.0), p(45.0, 25.0)]
    );
    assert_eq!(co.callout(), Some(p(50.0, 60.0)));
    assert_eq!(co.curve(), &[p(45.0, 52.0)]);
    // 3: Blur texture recomputed to exact new dimensions (100, 80) and shifted -20
    let blur_after = editor.elements()[3].blur.as_ref().unwrap();
    assert_eq!((blur_after.width(), blur_after.height()), (100, 80));
    assert_eq!(editor.elements()[3].points[0], p(60.0, 45.0));
    // 4: Magnifier target shifted -20, detached source remains at (20, 15)!
    let [src_after, _] = editor.elements()[4].lens_handles().unwrap();
    assert!((src_after.x - 20.0).abs() < 1e-3 && (src_after.y - 15.0).abs() < 1e-3);

    // Now execute horizontal StripInsert at split=30, delta=15, Sampled fill
    apply_strip(
        &mut editor,
        StripOp::Insert {
            axis: Axis::Horizontal,
            split: 30,
            delta: 15,
            fill: StripFill::Sampled,
        },
    );
    assert_eq!(editor.layers().unwrap().size, (100, 95));
    // Text box shifted +15 -> y=65..85; callout tip shifted +15 -> 75; blur texture -> (100, 95).
    assert_eq!(
        editor.elements()[1].points,
        vec![p(10.0, 65.0), p(50.0, 85.0)]
    );
    assert_eq!(
        editor.elements()[2].text.as_ref().unwrap().callout(),
        Some(p(50.0, 75.0))
    );
    let blur_ins = editor.elements()[3].blur.as_ref().unwrap();
    assert_eq!((blur_ins.width(), blur_ins.height()), (100, 95));
    // Inserted row 35 sampled exact background color #F4F7FB.
    let row35 = (35 * 100 + 10) * 4;
    assert_eq!(
        &editor.layers().unwrap().base[row35..row35 + 4],
        &[0xFB, 0xF7, 0xF4, 0xFF]
    );
}

#[test]
fn crop_view_convergence_and_single_step_undo_redo_restore_original_losslessly() {
    let mut editor = solid_editor(64, 48, [40, 80, 120, 255]);
    let original_layers = editor.layers().unwrap().clone();
    // Place an annotation inside the upcoming crop (at 20, 26) and a stamp inside the cut band.
    editor
        .insert_serial(p(20.0, 26.0), 4.0, "Segoe UI")
        .unwrap();
    editor.begin(Tool::Rectangle, p(15.0, 32.0)).unwrap();
    editor.extend(p(35.0, 36.0)).unwrap();
    assert!(editor.commit());

    // First apply a non-destructive CropView [x=10..50, y=8..38] (40x30)
    assert!(editor
        .crop_to(Rect {
            x: 10.0,
            y: 8.0,
            width: 40.0,
            height: 30.0,
        })
        .unwrap());
    let saved_crop = editor.crop_view();
    assert!(saved_crop.is_some());

    // Now StripCut horizontal [12..22) inside the cropped 40x30 visible frame -> becomes 40x20.
    // Original y=26 is local y=18 (inside [12..22) -> removed).
    // Original y=32..36 is local y=24..28 (after 22 -> shifted -10 to y=14..18).
    apply_strip(
        &mut editor,
        StripOp::Cut {
            axis: Axis::Horizontal,
            start: 12,
            end: 22,
            seam_hint: false,
        },
    );
    assert_eq!(editor.layers().unwrap().size, (40, 20));
    assert!(editor.crop_view().is_none());
    assert_eq!(editor.elements().len(), 1);
    assert_eq!(
        editor.elements()[0].points,
        vec![p(5.0, 14.0), p(25.0, 18.0)]
    );

    // Single undo restores the full 64x48 original Pixels (zero copy), CropView, and both elements!
    assert!(editor.undo());
    assert!(editor.layers().unwrap().same_storage(&original_layers));
    assert_eq!(editor.crop_view(), saved_crop);
    assert_eq!(editor.elements().len(), 2);
    assert_eq!(
        editor.elements()[1].points,
        vec![p(15.0, 32.0), p(35.0, 36.0)]
    );

    // Single redo returns precisely to the 40x20 stripped state!
    assert!(editor.redo());
    assert_eq!(editor.layers().unwrap().size, (40, 20));
    assert!(editor.crop_view().is_none());
    assert_eq!(editor.elements().len(), 1);
    assert_eq!(
        editor.elements()[0].points,
        vec![p(5.0, 14.0), p(25.0, 18.0)]
    );
}

#[test]
fn cancelled_and_stale_strip_plans_leave_document_untouched() {
    let mut editor = solid_editor(32, 32, [255, 255, 255, 255]);
    let cut = StripOp::Cut {
        axis: Axis::Vertical,
        start: 8,
        end: 16,
        seam_hint: false,
    };
    let plan = editor.prepare_strip(cut).unwrap().unwrap();
    assert!(matches!(plan.compute(|| true), Err(BlurError::Cancelled)));

    let ready = editor
        .prepare_strip(cut)
        .unwrap()
        .unwrap()
        .compute(|| false)
        .unwrap();
    // Mutate document revision before commit.
    editor.begin(Tool::Brush, p(2.0, 2.0)).unwrap();
    assert!(editor.commit());
    assert!(!editor.commit_strip(ready).unwrap());
    assert_eq!(editor.layers().unwrap().size, (32, 32));
}

#[test]
fn rotated_diamond_redaction_survives_partial_strip_cut_with_valid_quads_and_undoes() {
    let mut editor = solid_editor(64, 64, [20, 40, 60, 255]);
    let blur = BlurImage::with_strength(64, 64, vec![120; 64 * 64 * 4].into(), 3.0).unwrap();
    editor.begin_blur(p(18.0, 18.0), blur).unwrap();
    editor.mark_effect_rect().unwrap();
    editor.extend(p(46.0, 46.0)).unwrap();
    assert!(editor.commit());
    assert!(editor.rotate(0, 45.0).unwrap());

    apply_strip(
        &mut editor,
        StripOp::Cut {
            axis: Axis::Horizontal,
            start: 10,
            end: 34,
            seam_hint: false,
        },
    );
    assert_eq!(editor.layers().unwrap().size, (64, 40));
    assert!(
        !editor.elements().is_empty(),
        "surviving bottom half of rotated redaction must never be dropped"
    );
    let mut ids = std::collections::HashSet::new();
    for s in editor.elements() {
        assert!(s.effect_rect && crate::editor::effect_rect::valid(&s.points));
        assert!(ids.insert(s.annotation_id().to_owned()));
        let b = s.blur.as_ref().unwrap();
        assert_eq!((b.width(), b.height()), (64, 40));
    }
    let covers = |pt: Point| {
        editor.elements().iter().any(|s| {
            let q = &s.points;
            let sgn = |i: usize| {
                let (a, b) = (q[i], q[(i + 1) % 4]);
                (b.x - a.x) * (pt.y - a.y) - (b.y - a.y) * (pt.x - a.x)
            };
            (0..4).all(|i| sgn(i) >= -1e-3) || (0..4).all(|i| sgn(i) <= 1e-3)
        })
    };
    assert!(
        covers(p(32.0, 20.0)),
        "surviving lower diamond interior must stay redacted"
    );
    assert!(
        !covers(p(32.0, 4.0)),
        "unredacted upper rows must stay outside"
    );

    assert!(editor.undo());
    assert_eq!(editor.elements().len(), 1);
    assert_eq!(editor.elements()[0].rotation, 45.0);
}

#[test]
fn rotated_redaction_cut_preserves_one_identity_across_both_sides_and_history() {
    let mut editor = solid_editor(64, 64, [20, 40, 60, 255]);
    editor.begin(Tool::Mosaic, p(18.0, 18.0)).unwrap();
    editor.mark_effect_rect().unwrap();
    editor.extend(p(46.0, 46.0)).unwrap();
    assert!(editor.commit());
    assert!(editor.rotate(0, 45.0).unwrap());
    let original = editor.elements()[0].annotation_id().to_owned();
    apply_strip(
        &mut editor,
        StripOp::Cut {
            axis: Axis::Horizontal,
            start: 30,
            end: 34,
            seam_hint: false,
        },
    );
    let ids = |editor: &Editor| {
        editor
            .elements()
            .iter()
            .map(|s| s.annotation_id().to_owned())
            .collect::<Vec<_>>()
    };
    let first = ids(&editor);
    assert!(first.len() >= 2);
    assert_eq!(first[0], original);
    assert_eq!(
        first.iter().collect::<std::collections::HashSet<_>>().len(),
        first.len()
    );
    assert!(editor.undo());
    assert_eq!(ids(&editor), [original]);
    assert!(editor.redo());
    assert_eq!(ids(&editor), first);
}

#[test]
fn subpixel_crop_remnants_keep_every_covered_pixel_after_strip_mapping() {
    use crate::{editor_strip_vectors::VectorStripOp, solid_redact};
    for span in [0.5, 0.001, 0.00005] {
        let mut editor = solid_editor(32, 32, [20, 40, 60, 255]);
        editor.set_style(
            editor
                .style()
                .with_solid_mask(Some(crate::stroke_style::Color(64, 64, 64))),
        );
        editor
            .begin(Tool::Mosaic, p(10.0 - span, 12.0 - span))
            .unwrap();
        editor.mark_effect_rect().unwrap();
        editor.extend(p(20.0, 24.0)).unwrap();
        assert!(editor.commit());
        let clipped = crate::editor_strip_clip::prepare_cropped_elements(
            editor.elements(),
            Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 12.0,
            }),
        )
        .unwrap();
        let mapped = crate::editor_strip_vectors::transform_elements(
            &clipped,
            (0.0, 0.0),
            VectorStripOp::Cut {
                axis: Axis::Horizontal,
                start: 12.0,
                end: 20.0,
            },
        )
        .unwrap();
        let mut bytes = [20, 40, 60, 255].repeat(32 * 32);
        for stroke in mapped {
            assert_eq!(
                stroke.solid_mask,
                Some(crate::stroke_style::Color(64, 64, 64))
            );
            solid_redact::overwrite(
                &mut bytes,
                (32, 32),
                solid_redact::Mask::Quad(stroke.points.as_slice().try_into().unwrap()),
                [64, 64, 64],
            )
            .unwrap();
        }
        let pixel = |x: usize, y: usize| &bytes[(32 * y + x) * 4..(32 * y + x + 1) * 4];
        assert_eq!(pixel(9, 11), [64, 64, 64, 255], "span {span}");
        assert_eq!(pixel(8, 11), [20, 40, 60, 255], "span {span}");
        assert_eq!(pixel(9, 10), [20, 40, 60, 255], "span {span}");
    }
}
