//! Pure-icon panel layout, exclusive `预设流程` + `2..=6` stepper geometry, binary alpha mask
//! polarity, and per-task spatial approval compositing tests for O2 Spatial AI.
#[path = "pin_ai_spatial_hwnd_tests.rs"]
mod hwnd_tests;
#[path = "pin_ai_spatial_move_tests.rs"]
mod move_tests;

use crate::{
    ai_flow_contract::PresetFlow,
    desktop::{
        image::Image,
        pin_ai_spatial::{
            composer::layout::{compute_composer_layout, hit_test_composer, ComposerHit},
            model::{
                build_region_mask, compose_approved_image, sanitize_wire_prompt, AiTarget, AiTask,
                TaskRegionOutput, TaskStatus,
            },
            panel_layout::{
                compute_layout, compute_panel_size, hit_test, place_below_pin, primary_slot,
                tooltip_for_hit, HitPart, PrimarySlot, ToggleKind,
            },
        },
    },
};
use windows::Win32::Foundation::{POINT, RECT};
use zeroize::Zeroizing;

pub(super) fn solid_image(w: u32, h: u32, bgra: [u8; 4]) -> Image {
    Image {
        width: w,
        height: h,
        pixels: bgra.repeat((w * h) as usize).into(),
    }
}

fn pixel_at(im: &Image, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * im.width + x) * 4) as usize;
    [
        im.pixels[idx],
        im.pixels[idx + 1],
        im.pixels[idx + 2],
        im.pixels[idx + 3],
    ]
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn compact_strip_faces_and_expanded_rows_round_absolute_dip_edges() {
    let task = AiTask {
        id: 1,
        target: AiTarget::WholePin,
        prompt: Zeroizing::new(String::new()),
        preset: PresetFlow::None,
        references: vec![],
        status: TaskStatus::Queued,
        failure: None,
    };
    for (dpi, height, compact, wide, divider, top, bottom) in [
        (96, 38, 152, 188, 150, 5, 33),
        (120, 48, 190, 235, 188, 6, 41),
        (144, 57, 228, 282, 225, 8, 50),
        (192, 76, 304, 376, 300, 10, 66),
    ] {
        let px = |dip: i32| (dip * dpi as i32 + 48) / 96;
        for slot in [
            PrimarySlot::Hidden,
            PrimarySlot::SendAll { queued: 0 },
            PrimarySlot::ApplyAll,
        ] {
            let action = slot != PrimarySlot::Hidden;
            let size = compute_panel_size(999, 1600, 0, slot, dpi);
            assert_eq!(size, (if action { wide } else { compact }, height));
            let bar = compute_layout(size.0, &[], None, false, false, slot, 0, dpi);
            assert_eq!((bar.width, bar.height), size);
            for (i, (_, face)) in bar.toggles.iter().enumerate() {
                let x = i as i32 * 28;
                assert_eq!(*face, rect(px(6 + x), top, px(34 + x), bottom));
            }
            assert_eq!(bar.top_divider_x, action.then_some(divider));
            assert_eq!(
                bar.primary,
                action.then_some(rect(px(154), top, px(182), bottom))
            );
            assert_eq!(hit_test(&bar, POINT { x: divider, y: top }), None);
            if action {
                assert_eq!(
                    hit_test(&bar, POINT { x: px(154), y: top }),
                    Some(HitPart::Primary)
                );
            }

            let tasks = vec![task.clone(); 6];
            let size = compute_panel_size(240, 1600, tasks.len(), slot, dpi);
            assert_eq!(size.0, px(340));
            let list = compute_layout(size.0, &tasks, None, false, false, slot, 2, dpi);
            assert_eq!(list.toggles, bar.toggles);
            assert_eq!(
                (list.primary, list.top_divider_x),
                (bar.primary, bar.top_divider_x)
            );
            assert_eq!(list.divider_y, Some(height));
            assert_eq!(list.rows.len(), 4);
            for (i, row) in list.rows.iter().enumerate() {
                let y = px(44) + i as i32 * (px(28) + px(4));
                assert_eq!(row.row, rect(px(6), y, size.0 - px(6), y + px(28)));
            }
            assert_eq!(list.height, list.rows[3].row.bottom + px(6));
            assert_eq!(list.height, size.1);
        }
    }
    assert_eq!(
        compute_panel_size(640, 400, 1, PrimarySlot::Hidden, 96),
        (400, 78)
    );
    assert_eq!(
        compute_panel_size(640, 25, 0, PrimarySlot::Hidden, 96),
        (40, 38)
    );
}

#[test]
fn attached_ai_strip_wraps_the_whole_ctrl_e_stack_and_clamps_to_work() {
    let work = rect(0, 0, 800, 600);
    for (case, pin, stack, expected) in [
        (
            "flush",
            rect(100, 150, 420, 390),
            None,
            rect(88, 390, 240, 428),
        ),
        (
            "below both",
            rect(100, 0, 420, 240),
            Some(rect(88, 240, 620, 316)),
            rect(88, 316, 240, 354),
        ),
        (
            "above both",
            rect(100, 360, 420, 600),
            Some(rect(88, 284, 620, 360)),
            rect(88, 246, 240, 284),
        ),
        (
            "left clamp",
            rect(5, 80, 325, 320),
            None,
            rect(0, 320, 152, 358),
        ),
        (
            "right clamp",
            rect(700, 360, 800, 600),
            None,
            rect(648, 322, 800, 360),
        ),
        (
            "last free edge",
            rect(100, 0, 420, 560),
            Some(rect(88, 560, 620, 598)),
            rect(88, 560, 240, 598),
        ),
        (
            "no free edge",
            rect(100, 0, 420, 600),
            None,
            rect(88, 562, 240, 600),
        ),
    ] {
        assert_eq!(
            place_below_pin(pin, work, (152, 38), stack, 96),
            expected,
            "{case}"
        );
    }
    assert_eq!(
        place_below_pin(rect(100, 120, 420, 360), work, (190, 48), None, 120),
        rect(85, 360, 275, 408)
    );
}

#[test]
fn primary_slot_hides_send_unless_batch_mode_and_pure_icon_row_has_five_toggles() {
    let empty_layout = compute_layout(152, &[], None, false, false, PrimarySlot::Hidden, 0, 96);
    assert_eq!(empty_layout.toggles.len(), 5);
    assert_eq!(
        empty_layout.toggles.map(|(k, _)| k),
        [
            ToggleKind::AutoHint,
            ToggleKind::EditorOnPin,
            ToggleKind::FlowPolish,
            ToggleKind::BatchMode,
            ToggleKind::ExtraExpand,
        ]
    );
    assert!(
        empty_layout.divider_y.is_none(),
        "empty state renders compact pure-icon bar with zero explanatory prose"
    );
    for (kind, rc) in empty_layout.toggles {
        let mid = POINT {
            x: (rc.left + rc.right) / 2,
            y: (rc.top + rc.bottom) / 2,
        };
        let hit = hit_test(&empty_layout, mid).unwrap();
        assert_eq!(hit, HitPart::Toggle(kind));
        assert!(
            tooltip_for_hit(hit, PrimarySlot::Hidden).is_some_and(|s| !s.trim().is_empty()),
            "every pure-icon toggle has a non-empty tooltip"
        );
    }

    let queued_task = AiTask {
        id: 1,
        target: AiTarget::WholePin,
        prompt: Zeroizing::new("warm sunset".to_owned()),
        preset: PresetFlow::None,
        references: Vec::new(),
        status: TaskStatus::Queued,
        failure: None,
    };
    let review_task = AiTask {
        id: 2,
        target: AiTarget::WholePin,
        prompt: Zeroizing::new("add light beam".to_owned()),
        preset: PresetFlow::None,
        references: Vec::new(),
        status: TaskStatus::Review { approved: true },
        failure: None,
    };

    for (name, batch, expand, in_review, tasks, expected) in [
        (
            "direct_no_review",
            false,
            false,
            false,
            vec![queued_task.clone()],
            PrimarySlot::Hidden,
        ),
        (
            "batch_with_queued",
            true,
            false,
            false,
            vec![queued_task],
            PrimarySlot::SendAll { queued: 1 },
        ),
        (
            "review_in_place",
            false,
            false,
            true,
            vec![review_task.clone()],
            PrimarySlot::ApplyAll,
        ),
        (
            "extra_expand_skips_apply",
            false,
            true,
            true,
            vec![review_task],
            PrimarySlot::Hidden,
        ),
    ] {
        let got = primary_slot(batch, expand, in_review, &tasks);
        assert_eq!(got, expected, "case {name}");
        let layout = compute_layout(340, &tasks, None, expand, in_review, got, 0, 96);
        assert_eq!(
            layout.primary.is_some(),
            expected != PrimarySlot::Hidden,
            "case {name}"
        );
    }
}

#[test]
fn composer_layout_shows_layer_stepper_only_for_split_layers_and_chips_hit_test() {
    let refs = vec![
        ("@r8a10".to_owned(), "钉图1".to_owned()),
        ("@r9d89".to_owned(), "钉图2·2层".to_owned()),
    ];
    for preset in [
        PresetFlow::None,
        PresetFlow::ExtractAndFill,
        PresetFlow::ExtractSubject,
        PresetFlow::MaskRedraw,
    ] {
        let lay = compute_composer_layout(&refs, preset, 96);
        assert!(lay.stepper_box.is_none(), "no stepper for {preset:?}");
        assert_eq!(lay.chips.len(), 2);
    }

    let split_lay = compute_composer_layout(&refs, PresetFlow::SplitLayers { count: 4 }, 96);
    let (_, minus, plus) = split_lay
        .stepper_box
        .expect("SplitLayers shows 2..=6 stepper");
    assert_eq!(
        hit_test_composer(
            &split_lay,
            POINT {
                x: (minus.left + minus.right) / 2,
                y: (minus.top + minus.bottom) / 2,
            }
        ),
        Some(ComposerHit::LayerMinus)
    );
    assert_eq!(
        hit_test_composer(
            &split_lay,
            POINT {
                x: (plus.left + plus.right) / 2,
                y: (plus.top + plus.bottom) / 2,
            }
        ),
        Some(ComposerHit::LayerPlus)
    );
    let c0 = &split_lay.chips[0];
    assert_eq!(
        hit_test_composer(
            &split_lay,
            POINT {
                x: c0.insert.left + 4,
                y: (c0.insert.top + c0.insert.bottom) / 2,
            }
        ),
        Some(ComposerHit::ChipInsert(0))
    );
    assert_eq!(
        hit_test_composer(
            &split_lay,
            POINT {
                x: (c0.remove.left + c0.remove.right) / 2,
                y: (c0.remove.top + c0.remove.bottom) / 2,
            }
        ),
        Some(ComposerHit::ChipRemove(0))
    );
}

#[test]
fn per_task_approval_and_binary_alpha_mask_polarity_match_flow_contract() {
    let clean = sanitize_wire_prompt("Line 1\r\nLine 2\t  with   spaces").unwrap();
    assert_eq!(&*clean, "Line 1 Line 2 with spaces");

    let mask = build_region_mask((100, 100), &[[20, 20, 20, 20]]).expect("valid partial mask");
    assert_eq!(
        mask[(30 * 100 + 30) * 4 + 3],
        0,
        "editable inside has alpha 0"
    );
    assert_eq!(mask[3], 255, "protected outside has alpha 255");

    let base = solid_image(80, 80, [20, 20, 20, 255]);
    let red_gen = solid_image(80, 80, [0, 0, 240, 255]);
    let blue_gen = solid_image(80, 80, [240, 0, 0, 255]);

    let mut tasks = vec![
        AiTask {
            id: 10,
            target: AiTarget::Controls {
                key: "e0".to_owned(),
                indices: vec![0],
                layer_ids: Vec::new(),
                label: "Item #1".to_owned(),
                image_bounds: Some([4, 4, 20, 20]),
            },
            prompt: Zeroizing::new("red corner".to_owned()),
            preset: PresetFlow::None,
            references: Vec::new(),
            status: TaskStatus::Review { approved: true },
            failure: None,
        },
        AiTask {
            id: 20,
            target: AiTarget::Controls {
                key: "e1".to_owned(),
                indices: vec![1],
                layer_ids: Vec::new(),
                label: "Item #2".to_owned(),
                image_bounds: Some([52, 52, 20, 20]),
            },
            prompt: Zeroizing::new("blue corner".to_owned()),
            preset: PresetFlow::None,
            references: Vec::new(),
            status: TaskStatus::Review { approved: true },
            failure: None,
        },
    ];
    let outputs = vec![
        TaskRegionOutput {
            task_id: 10,
            targeted_annotation_ids: vec![],
            cleanup: Default::default(),
            region: Some([4, 4, 20, 20]),
            image: red_gen,
        },
        TaskRegionOutput {
            task_id: 20,
            targeted_annotation_ids: vec![],
            cleanup: Default::default(),
            region: Some([52, 52, 20, 20]),
            image: blue_gen,
        },
    ];

    let both = compose_approved_image(&base, &outputs, &tasks).unwrap();
    assert_eq!(pixel_at(&both, 14, 14), [0, 0, 240, 255]);
    assert_eq!(pixel_at(&both, 62, 62), [240, 0, 0, 255]);

    tasks[0].status = TaskStatus::Review { approved: false };
    let partial = compose_approved_image(&base, &outputs, &tasks).unwrap();
    assert_eq!(pixel_at(&partial, 14, 14), [20, 20, 20, 255]);
    assert_eq!(pixel_at(&partial, 62, 62), [240, 0, 0, 255]);
}
