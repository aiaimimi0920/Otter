//! Shared layout, clicks, and single-root selections; clipboard/commands are data results only, without user-content access.
use super::*;
use serde_json::json;

fn formula_view(mut visuals: Vec<Visual>) -> Views {
    use crate::extension_visual::{structured, tests::formula_fixture};
    let (catalog, item) = formula_fixture(structured::STRUCTURED_FORMULA);
    let catalog =
        crate::loom_extension_snapshot::Snapshot::parse(&serde_json::to_vec(&catalog).unwrap())
            .unwrap();
    let saved = crate::unit_attachment_store::tests::store(vec![item]);
    structured::project_formulas(&catalog, &saved, 4, [200, 120], &mut visuals);
    Views::prepare(visuals, [200., 120.]).unwrap()
}

#[test]
fn ocr_selection_formula_is_an_atomic_box_and_never_opens_an_editor() {
    let v = formula_view(vec![]);
    for (scale, from, to) in [(1., 120., 120.), (1., 25., 125.), (2., 125., 25.)] {
        v.resize([200. * scale, 120. * scale]).unwrap();
        let p = [from * scale, 68. * scale];
        let hit = v.hit(p).unwrap();
        assert!(v.ocr_formula(&hit));
        assert!(v.ocr_row(&hit).is_none());
        assert!(v.begin(p, false).unwrap());
        assert!(!v.ocr_formula_selected());
        assert!(!v.update([p[0] + 0.2, p[1]]).unwrap());
        if from != to {
            assert!(v.update([to * scale, p[1]]).unwrap());
            assert!(!v.update([to * scale + 1., p[1]]).unwrap());
        }
        assert!(matches!(
            v.finish([to * scale, 68. * scale], Modifiers::default())
                .unwrap(),
            Outcome::Selected
        ));
        assert!(v.ocr_formula_selected());
        let (text, rects) = v.ocr_selection().unwrap().unwrap();
        assert_eq!(text, "$$x^2$$");
        assert_eq!(rects.len(), 1);
        let r = rects[0];
        for (actual, want) in [
            (r.left, 20.),
            (r.top, 30.),
            (r.right, 140.),
            (r.bottom, 78.),
        ] {
            assert!(
                (actual - want * scale).abs() < 0.02,
                "{actual} vs {want} at {scale}"
            );
        }
        let parts = v.ocr_fragments().unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].0, text);
        assert!(parts[0].2);
        v.cancel(true);
        assert!(!v.ocr_formula_selected() && v.ocr_fragments().unwrap().is_empty());
    }
}

#[test]
fn ocr_selection_mixed_fragments_keep_reading_order_and_text_in_both_directions() {
    let rows = [(0., "前文ABC"), (90., "结束xyz")].map(|(top, text)| {
        otter_core::native_ocr_text::LineBox {
            top,
            left: 4.,
            width: 180.,
            height: 20.,
            words: vec![],
            text: text.into(),
        }
    });
    let scene = otter_core::native_ocr_scene::selection_scene(200, 120, rows.iter().enumerate());
    let v = formula_view(vec![crate::extension_visual::local_ocr(&scene, 4).unwrap()]);
    let (first, last) = ([4.1, 10.], [183., 100.]);
    assert!(v.begin(first, false).unwrap());
    assert!(!v.update([4.2, 10.]).unwrap());
    assert!(v.update([183., 10.]).unwrap());
    assert!(!v.update([182., 10.]).unwrap());
    // Identical caret offset on a different row does change the selection.
    assert!(v.update(last).unwrap());
    assert!(!v.update([182., 100.]).unwrap());
    v.cancel(true);
    for (start, end) in [(first, last), (last, first)] {
        assert!(v.begin(start, false).unwrap());
        assert!(matches!(
            v.finish(end, Modifiers::default()).unwrap(),
            Outcome::Selected
        ));
        let (text, _) = v.ocr_selection().unwrap().unwrap();
        assert_eq!(text, "前文ABC\n$$x^2$$\n结束xyz");
        assert!(v.ocr_formula_selected());
        let parts = v.ocr_fragments().unwrap();
        assert_eq!(
            parts.iter().map(|(s, _, _)| s.as_str()).collect::<String>(),
            text
        );
        assert_eq!(
            parts
                .iter()
                .filter(|(s, r, _)| s == "\n" && r.empty())
                .count(),
            2
        );
        assert_eq!(parts.iter().filter(|(_, _, formula)| *formula).count(), 1);
        assert!(parts[0].1.right <= parts[1].1.left + 0.01);
    }
}

fn ocr_boxes(size: [u32; 2], boxes: &[(&str, f64, f64, f64, f64)]) -> Visual {
    let rows: Vec<_> = boxes
        .iter()
        .map(
            |&(text, left, top, width, height)| otter_core::native_ocr_text::LineBox {
                top,
                left,
                width,
                height,
                words: vec![],
                text: text.into(),
            },
        )
        .collect();
    let scene =
        otter_core::native_ocr_scene::selection_scene(size[0], size[1], rows.iter().enumerate());
    crate::extension_visual::local_ocr(&scene, 4).unwrap()
}

#[test]
fn ocr_selection_visual_rows_cross_short_tails_and_gap_starts_in_both_directions() {
    // WinRT may report the right half first and stagger the boxes in a row.
    // At x=760, the preceding row is always nearer in 2D than the next tail.
    let visual = ocr_boxes(
        [815, 300],
        &[
            ("tail", 600., 77., 167., 21.),
            ("suffix", 149., 109., 191., 18.),
            ("head", 14., 77., 579., 21.),
            ("next", 14., 107., 129., 19.),
        ],
    );
    let v = Views::prepare(vec![visual], [815., 300.]).unwrap();
    let first = [14.1, 87.];
    for (start, end) in [
        (first, [760., 116.]),
        (first, [760., 104.]),
        ([344., 116.], [5., 87.]),
    ] {
        assert!(v.begin(start, false).unwrap());
        assert!(v.update([760., 87.]).unwrap());
        assert!(matches!(
            v.finish(end, Modifiers::default()).unwrap(),
            Outcome::Selected
        ));
        let (text, rects) = v.ocr_selection().unwrap().unwrap();
        assert_eq!(text, "head tail\nnext suffix", "{start:?} -> {end:?}");
        assert_eq!(rects.len(), 4);
        for (r, edge) in rects.iter().zip([593., 767., 143., 340.]) {
            assert!((r.right - edge).abs() < 1., "{r:?} vs {edge}");
        }
        let parts = v.ocr_fragments().unwrap();
        assert_eq!(
            parts.iter().map(|(s, _, _)| s.as_str()).collect::<String>(),
            text
        );
        assert_eq!(parts.iter().filter(|(s, _, _)| s == "\n").count(), 1);
        assert!(parts.iter().all(|(_, _, formula)| !formula));
    }
    let gap = [146., 117.];
    assert!(v
        .ocr_hit_boxes()
        .iter()
        .any(|r| r.left <= gap[0] && r.right > gap[0] && r.top <= gap[1] && r.bottom > gap[1]));
    assert!(v.begin(gap, false).unwrap());
    assert!(matches!(
        v.finish(gap, Modifiers::default()).unwrap(),
        Outcome::None
    ));
    assert!(v.begin(gap, false).unwrap());
    assert!(matches!(
        v.finish([344., 117.], Modifiers::default()).unwrap(),
        Outcome::Selected
    ));
    assert_eq!(v.selected_text().unwrap().as_deref(), Some("suffix"));
    assert!(v.hit([500., 160.]).is_none());
}

#[test]
fn ocr_selection_gap_next_to_a_formula_keeps_one_atomic_box_across_lines() {
    let mut visual = ocr_boxes(
        [200, 120],
        &[
            ("B", 148., 40., 48., 20.),
            ("End", 4., 90., 192., 20.),
            ("A", 2., 40., 12., 20.),
        ],
    );
    visual.scene["children"][0]["children"][0]["id"] = "ocr-text-2-part-2".into();
    let v = formula_view(vec![visual]);
    let suffix = [160., 50.];
    assert!(v.begin(suffix, false).unwrap());
    assert!(matches!(
        v.finish(suffix, Modifiers::default()).unwrap(),
        Outcome::Edit(2)
    ));
    let (gap, end) = ([18., 50.], [195., 100.]);
    let hit = v.hit(gap).unwrap();
    assert!(v.ocr_formula(&hit) && v.ocr_run(&hit));
    for (from, to, expected) in [
        (gap, end, "$$x^2$$ B\nEnd"),
        (end, gap, "$$x^2$$ B\nEnd"),
        ([2.1, 50.], end, "A $$x^2$$ B\nEnd"),
    ] {
        assert!(v.begin(from, false).unwrap());
        assert!(matches!(
            v.finish(to, Modifiers::default()).unwrap(),
            Outcome::Selected
        ));
        let (text, _) = v.ocr_selection().unwrap().unwrap();
        assert_eq!(text, expected);
        let parts = v.ocr_fragments().unwrap();
        assert_eq!(
            parts.iter().map(|(s, _, _)| s.as_str()).collect::<String>(),
            text
        );
        let formulas: Vec<_> = parts.iter().filter(|(_, _, f)| *f).collect();
        assert_eq!(formulas.len(), 1);
        assert!((formulas[0].1.left - 20.).abs() < 0.02);
        assert!((formulas[0].1.right - 140.).abs() < 0.02);
    }
}

fn view(local_copy: bool) -> Views {
    Views::prepare(vec![Visual {
        plugin:crate::extension_visual::OCR.into(),attachment:"ocr-result".into(),descriptor:"view".into(),
        bounds:Bounds::Fixed([4.,6.,180.,96.]),command:Some("copy-block".into()),local_copy,generation:17,revision:9,placeholder:false,unavailable:None,
        scene:json!({"id":"root","type":"stack","layout":{"position":"relative","width":180,"height":96},
            "props":{"eventPayload":{"text":"ancestor text must not replace display text"}},
            "events":{"click":"copy-block"},"children":[
                {"id":"one","type":"text","props":{"text":"First\nSecond","selectable":true},
                    "layout":{"position":"absolute","left":0,"top":0,"width":180,"height":44},"style":{"whiteSpace":"pre"}},
                {"id":"two","type":"text","props":{"text":"Other block","selectable":true},
                    "layout":{"position":"absolute","left":0,"top":55,"width":180,"height":32}}
            ]})
    }], [192., 108.]).unwrap()
}
fn point(v: &Views, id: &str) -> [f32; 2] {
    let p = v.items[0].1.borrow();
    let item = p.text().items().iter().find(|t| t.node_id() == id).unwrap();
    let r = item.selection_rects(0..1).unwrap()[0];
    [r.left + 4.1, (r.top + r.bottom) / 2. + 6.]
}
#[test]
fn unit_relative_fallback_reflows_text_hits_and_offline_badges_never_take_input() {
    let mut c = crate::extension_visual::tests::catalog_value();
    c["contributions"]["renderers"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    let c =
        crate::loom_extension_snapshot::Snapshot::parse(&serde_json::to_vec(&c).unwrap()).unwrap();
    let store = crate::extension_visual::availability_tests::text_store();
    let v = Views::prepare(
        crate::extension_visual::project(Some(&c), &store, 4),
        [64.; 2],
    )
    .unwrap();
    assert_eq!(v.rects()[0].right, 64.);
    assert!(v.hit([60., 12.]).is_some());
    v.resize([128., 64.]).unwrap();
    assert_eq!(v.rects()[0].right, 128.);
    let point = [120., 12.];
    assert!(v.begin(point, false).unwrap());
    let Outcome::Copy(text) = v.finish(point, Modifiers::default()).unwrap() else {
        panic!("not local fallback copy")
    };
    assert_eq!(text, "原文\n第二行");
    let offline = Views::prepare(
        crate::extension_visual::project(None, &store, 4),
        [128., 64.],
    )
    .unwrap();
    assert!(offline.rects().is_empty());
    assert!(offline.hit([8., 8.]).is_none());
    assert!(!offline.begin([8., 8.], false).unwrap());
}
#[test]
fn local_click_copies_only_the_displayed_text_node_with_original_newlines() {
    let v = view(true);
    let p = point(&v, "one");
    assert!(v.begin(p, false).unwrap());
    let Outcome::Copy(text) = v.finish(p, Modifiers::default()).unwrap() else {
        panic!("not local copy")
    };
    assert_eq!(text, "First\nSecond");
    assert!(!v.dragging());
    assert_eq!(v.selected_text().unwrap(), None);
}
#[test]
fn selectable_root_trailing_space_uses_display_text_not_ancestor_action_payload() {
    let v = view(true);
    let glyph = point(&v, "one");
    let blank = [170., glyph[1]];
    v.begin(blank, false).unwrap();
    let Outcome::Copy(text) = v.finish(blank, Modifiers::default()).unwrap() else {
        panic!("not local copy")
    };
    assert_eq!(text, "First\nSecond");
    v.begin(blank, false).unwrap();
    v.finish(glyph, Modifiers::default()).unwrap();
    assert_eq!(v.selected_text().unwrap().as_deref(), Some("First"));
}
#[test]
fn drag_is_locked_to_initial_text_root_and_never_fires_whole_block_copy_or_command() {
    let v = view(true);
    let first = point(&v, "one");
    let second = point(&v, "two");
    v.begin(first, false).unwrap();
    v.update(second).unwrap();
    assert!(matches!(
        v.finish([170., second[1]], Modifiers::default()).unwrap(),
        Outcome::None
    ));
    assert_eq!(v.selected_text().unwrap().as_deref(), Some("First\nSecond"));
    v.cancel(false);
    assert!(v.selected_text().unwrap().is_some());
    v.cancel(true);
    assert_eq!(v.selected_text().unwrap(), None);
}
#[test]
fn double_click_selects_word_and_does_not_invoke_parent_or_minify() {
    let v = view(true);
    let p = point(&v, "one");
    v.begin(p, true).unwrap();
    assert!(matches!(
        v.finish(p, Modifiers::default()).unwrap(),
        Outcome::None
    ));
    assert_eq!(v.selected_text().unwrap().as_deref(), Some("First"));
}
#[test]
fn nonlocal_surface_click_has_descriptor_generation_attachment_revision_and_exact_payload() {
    let v = view(false);
    let p = point(&v, "one");
    v.begin(p, false).unwrap();
    let Outcome::Command { command, input } = v
        .finish(
            p,
            Modifiers {
                ctrl_key: true,
                ..Default::default()
            },
        )
        .unwrap()
    else {
        panic!("not command")
    };
    assert_eq!(command, "copy-block");
    assert_eq!(
        input,
        json!({"surfaceEvent":{"attachmentId":"ocr-result","nodeId":"root","event":"click",
        "action":"copy-block","class":"discrete","generation":17,"baseRevision":9,
        "modifiers":{"ctrlKey":true,"altKey":false,"shiftKey":false,"metaKey":false},
        "payload":{"text":"ancestor text must not replace display text"}}})
    );
}
#[test]
fn cancelled_or_moved_press_cannot_execute_and_empty_overlay_space_does_not_hit() {
    let v = view(true);
    let p = point(&v, "one");
    v.begin(p, false).unwrap();
    v.cancel(false);
    assert!(matches!(
        v.finish(p, Modifiers::default()).unwrap(),
        Outcome::None
    ));
    // Remove ancestor click to distinguish selectable glyphs from the overlay bounds.
    let mut visual = v.items[0].0.scene.clone();
    visual.as_object_mut().unwrap().remove("events");
    let mut v = view(true);
    v.items[0].0.scene = visual.clone();
    v.items[0]
        .1
        .borrow_mut()
        .replace(
            crate::surface_scene::Scene::parse(&serde_json::to_vec(&visual).unwrap()).unwrap(),
            crate::surface_viewport::style(),
            crate::surface_viewport::context([180., 96.]),
            [180., 96.],
        )
        .unwrap();
    assert!(v.hit([170., 100.]).is_none());
    assert!(v.hit([1., 1.]).is_none());
}
