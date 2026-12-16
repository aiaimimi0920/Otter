//! Offline flow contracts: mock only the two authorized network calls.
use crate::{
    ai_flow_contract::*,
    ai_flow_grid::{self as grid, Grid},
    ai_flow_polish as polish,
    ai_flow_verify::{run_with, FlowRequest},
    device_request_cancel::Cancel,
    image_decode::Image,
    loom_image_task::{DecodedPlane, Fault, RawOutput},
};
use serde_json::json;
use zeroize::Zeroizing;

fn solid(w: u32, h: u32, c: u8) -> Image {
    Image {
        width: w,
        height: h,
        pixels: [c, 0, 0, 255].repeat((w * h) as usize).into(),
    }
}
fn cutout(x: usize, c: u8) -> Image {
    let mut bytes = vec![0; 12];
    bytes[4 * x..4 * x + 4].copy_from_slice(&[c, 0, 0, 128]);
    Image {
        width: 3,
        height: 1,
        pixels: bytes.into(),
    }
}
fn output(images: Vec<Image>) -> RawOutput {
    RawOutput {
        images: images
            .into_iter()
            .map(|image| DecodedPlane {
                has_alpha: image.pixels.chunks_exact(4).any(|p| p[3] == 0),
                opaque: image.pixels.chunks_exact(4).all(|p| p[3] == 255),
                image,
            })
            .collect(),
    }
}
fn request(preset: PresetFlow, polish_enabled: bool) -> FlowRequest {
    FlowRequest {
        base_image: solid(3, 1, 1),
        composited_guide: None,
        scene_manifest: Default::default(),
        mask: None,
        references: vec![],
        prompt: Zeroizing::new("原始意图".into()),
        preset,
        polish_enabled,
        reviewed: true,
    }
}
fn reference(i: u64) -> ReferenceEntry {
    (
        RefBinding {
            uid: next_ref_uid(i),
            label: "private.png".into(),
        },
        solid(3, 1, i as u8),
    )
}
fn plan(action: &str, count: u8, alpha: bool) -> String {
    json!({"image_request":{"optimized_prompt":"optimized","use_1k_grid":true,
        "transparent_background":alpha && action=="replace_canvas","use_mask":false},
        "post_flow":{"action":action,"expected_count":count,"require_transparent_foreground":alpha}}).to_string()
}

#[test]
fn preset_count_defaults_clamps_and_dual_planner_cannot_override_a_preset() {
    let default: PresetFlow = serde_json::from_str(r#"{"SplitLayers":{}}"#).unwrap();
    assert_eq!(default.contract().expected_count, 4);
    for (count, n) in [(0, 2), (2, 2), (4, 4), (255, 6)] {
        assert_eq!(
            PresetFlow::SplitLayers { count }.contract().expected_count,
            n
        );
    }
    let valid = plan("mount_scene_layers", 6, true);
    let scene = Default::default();
    let parsed =
        polish::parse_plan(&format!("```json\n{valid}\n```"), default, false, &scene).unwrap();
    assert_eq!(parsed.preset(), PresetFlow::SplitLayers { count: 6 });
    assert!(polish::parse_plan(&valid, PresetFlow::ExtractAndFill, false, &scene).is_err());
    for bad in [
        format!("{valid} trailing"),
        format!("prefix {valid}"),
        plan("mount_scene_layers", 1, true),
        plan("mount_scene_layers", 3, false),
        plan("extract_and_inpaint", 2, true),
        plan("spawn_independent_pins", 7, false),
        plan("replace_canvas", 0, false),
        plan("untrusted", 1, false),
        valid.replace("optimized_prompt", "extra"),
    ] {
        assert!(
            polish::parse_plan(&bad, PresetFlow::None, false, &scene).is_err(),
            "{bad}"
        );
    }
    assert!(polish::parse_plan(&valid, PresetFlow::None, true, &scene).is_ok());
    assert!(polish::correction(r#"{"pass":"true","reason":"","corrected_prompt":""}"#).is_err());
}

#[test]
fn registration_is_integer_only_and_opaque_padding_protects_the_mask() {
    let g = Grid::select((1279, 719), true).unwrap();
    assert_eq!((g.ratio, g.origin), ("16:9", (32, 18)));
    assert_eq!(Grid::select((250, 2000), true).unwrap().ratio, "1:4");
    assert!(Grid::select((250, 2600), true).is_none());
    assert!(Grid::select((1920, 1080), false).is_none());
    let base = solid(1279, 719, 71);
    let padded = g.pad(&base).unwrap();
    assert_eq!(&padded.pixels[..4], &[255; 4]);
    assert_eq!(g.unpad(&padded).unwrap().pixels, base.pixels);
    assert!(g.unpad(&base).is_err());
    let mask = g.pad_mask(&vec![0; base.pixels.len()].into()).unwrap();
    assert_eq!(mask[3], 255);
    assert_eq!(mask[((18 * 1344 + 32) * 4) + 3], 0);
}

#[test]
fn resolved_reference_numbers_follow_addition_order_but_ids_survive_deletion() {
    let mut refs = vec![reference(0x8a1), reference(2), reference(0x2f5)];
    let (text, images) = resolve_prompt_references(
        "把第一张图和第三张图融合 第2张图 图1 FIRST image third reference image @r0002",
        &refs,
        4,
    )
    .unwrap();
    assert!(text.starts_with("把@r08a1和@r02f5融合 @r0002 @r08a1 @r08a1 @r02f5 @r0002"));
    assert!(text.contains("NOT a reference") && !text.contains("private.png"));
    assert!(images[2].pixels.same_storage(&refs[2].1.pixels));
    refs.remove(0);
    assert_eq!(unused_ref_uid(65538, &refs).unwrap(), "@r0003");
    let (text, _) = resolve_prompt_references("第1张图 2nd image 图12 @r02f5", &refs, 2).unwrap();
    assert!(text.starts_with("@r0002 @r02f5 图12 @r02f5"));
    assert!(resolve_prompt_references("@r08a1", &refs, 4).is_err());
    assert!(resolve_prompt_references("x", &refs, 1).is_err());
    refs.push(reference(2));
    assert!(resolve_prompt_references("x", &refs, 4).is_err());
}

#[test]
fn free_requests_keep_all_variants_and_missing_mask_never_posts() {
    let result = run_with(
        request(PresetFlow::None, false),
        4,
        &Cancel::new(),
        |raw| {
            assert_eq!(raw.prompt.as_str(), "原始意图");
            assert!(raw.image_size.is_none());
            Ok(output(vec![solid(3, 1, 4), solid(1, 2, 8)]))
        },
        |_| panic!(),
    )
    .unwrap();
    let FlowOutcome::IndependentPins { images } = result else {
        panic!()
    };
    assert_eq!(images.len(), 2);
    assert_eq!(grid::size(&images[1]), (1, 2));
    assert!(matches!(
        run_with(
            request(PresetFlow::MaskRedraw, true),
            4,
            &Cancel::new(),
            |_| panic!(),
            |_| panic!()
        ),
        Err(Fault::Invalid)
    ));
}

#[test]
fn masked_grid_roundtrip_restores_every_protected_pixel_and_subject_rejects_padding_only_alpha() {
    let mut req = request(PresetFlow::MaskRedraw, false);
    req.base_image = solid(20, 18, 1);
    let mut mask = vec![255; 20 * 18 * 4];
    mask[3] = 0;
    req.mask = Some(mask.into());
    let result = run_with(
        req,
        4,
        &Cancel::new(),
        |raw| {
            assert!(raw.mask.is_some());
            assert_eq!(raw.image_size.as_deref(), Some("1K"));
            Ok(output(vec![solid(raw.image.width, raw.image.height, 9)]))
        },
        |_| panic!(),
    )
    .unwrap();
    let FlowOutcome::CanvasEdit { edited } = result else {
        panic!()
    };
    assert_eq!(grid::size(&edited), (20, 18));
    assert_eq!(edited.pixels[0], 9);
    assert!(edited.pixels[4..]
        .chunks_exact(4)
        .all(|p| p == [1, 0, 0, 255]));
    let mut req = request(PresetFlow::ExtractSubject, false);
    req.base_image = solid(16, 16, 1);
    let mut calls = 0;
    let result = run_with(
        req,
        4,
        &Cancel::new(),
        |raw| {
            calls += 1;
            assert_eq!(raw.background.as_deref(), Some("transparent"));
            let mut img = solid(1024, 1024, 3);
            img.pixels.as_mut_unique().unwrap()[3] = 0;
            Ok(output(vec![img]))
        },
        |_| panic!(),
    );
    assert!(matches!(result, Err(Fault::Invalid)));
    assert_eq!(calls, 2);
}

#[test]
fn extraction_joins_complementary_halves_in_premultiplied_order() {
    let result = run_with(
        request(PresetFlow::ExtractAndFill, false),
        4,
        &Cancel::new(),
        |raw| {
            assert!(raw.prompt.contains("LEFT") && raw.prompt.contains("RIGHT"));
            Ok(output(vec![solid(3, 1, 4), cutout(0, 20), cutout(1, 30)]))
        },
        |_| panic!(),
    )
    .unwrap();
    let FlowOutcome::ExtractAndInpaint {
        background,
        extracted,
    } = result
    else {
        panic!()
    };
    assert_eq!(background.pixels[0], 4);
    assert_eq!(
        &*extracted.pixels,
        &[20, 0, 0, 128, 30, 0, 0, 128, 0, 0, 0, 0]
    );
    let overlap = grid::union(cutout(0, 20), &cutout(0, 30)).unwrap();
    assert_eq!(&overlap.pixels[..4], &[40, 0, 0, 192]);
}

#[test]
fn hard_repair_precedes_vision_and_consumes_the_only_retry() {
    let mut calls = 0;
    let mut chats = 0;
    let result = run_with(
        request(PresetFlow::None, true),
        4,
        &Cancel::new(),
        |raw| {
            calls += 1;
            assert!(raw.prompt.contains("exactly 2"));
            if calls == 1 {
                return Ok(output(vec![]));
            }
            assert!(raw.prompt.contains("Correct the previous"));
            Ok(output(vec![solid(3, 1, 2), cutout(1, 20)]))
        },
        |chat| {
            chats += 1;
            assert!(chat.reviewed && chat.user_prompt.contains("原始意图"));
            if chats == 1 {
                return Ok(plan("mount_scene_layers", 2, true));
            }
            assert_eq!(chat.images.len(), 3);
            Ok(r#"{"pass":false,"reason":"minor","corrected_prompt":"again"}"#.into())
        },
    )
    .unwrap();
    assert_eq!((calls, chats), (2, 2));
    let FlowOutcome::SceneLayers { foregrounds, .. } = result else {
        panic!()
    };
    assert_eq!(foregrounds.len(), 1);
}

#[test]
fn visual_retry_uses_the_correction_once_and_rechecks_pixels() {
    for valid in [true, false] {
        let mut calls = 0;
        let mut chats = 0;
        let result = run_with(
            request(PresetFlow::ExtractSubject, true),
            4,
            &Cancel::new(),
            |raw| {
                calls += 1;
                assert!(raw
                    .prompt
                    .contains(if calls == 1 { "optimized" } else { "refined" }));
                Ok(output(vec![if valid || calls == 1 {
                    cutout(1, calls)
                } else {
                    solid(1, 3, 7)
                }]))
            },
            |chat| {
                chats += 1;
                if chats == 1 {
                    assert!(chat.system_prompt.contains("HARD baseline"));
                    return Ok(plan("replace_canvas", 1, true));
                }
                Ok(r#"{"pass":false,"reason":"color","corrected_prompt":"refined"}"#.into())
            },
        );
        assert_eq!(calls, 2);
        if valid {
            assert_eq!(chats, 3);
            let FlowOutcome::ExtractedSubject { subject } = result.unwrap() else {
                panic!()
            };
            assert_eq!(subject.pixels[4], 2);
        } else {
            assert_eq!(chats, 2);
            assert!(matches!(result, Err(Fault::Invalid)));
        }
    }
}

#[test]
fn transport_faults_and_cancellation_never_schedule_another_generation() {
    for fault in [
        Fault::Offline,
        Fault::Invalid,
        Fault::Timeout,
        Fault::Changed,
        Fault::Stopped,
    ] {
        let mut calls = 0;
        let r = run_with(
            request(PresetFlow::None, false),
            4,
            &Cancel::new(),
            |_| {
                calls += 1;
                Err(fault)
            },
            |_| panic!(),
        );
        assert_eq!((r.err(), calls), (Some(fault), 1));
    }
    let cancel = Cancel::new();
    let r = run_with(
        request(PresetFlow::None, true),
        4,
        &cancel,
        |_| panic!(),
        |_| {
            cancel.cancel();
            Ok(plan("replace_canvas", 1, false))
        },
    );
    assert_eq!(r.err(), Some(Fault::Stopped));
}

#[test]
fn six_variants_fit_the_six_image_vision_envelope_without_losing_either_tail() {
    let images: Vec<_> = (1..=6).map(|c| solid(512, 32, c)).collect();
    let post = polish::parse_plan(
        &plan("spawn_independent_pins", 6, false),
        PresetFlow::None,
        false,
        &Default::default(),
    )
    .unwrap()
    .post_flow;
    let chat = polish::verification(&images[0], &images, "six", &post, false).unwrap();
    assert_eq!(chat.images.len(), 6);
    assert!(chat.images.iter().all(|i| i.width.max(i.height) <= 384));
    let pair = &chat.images[5].pixels;
    assert_eq!((pair[0], pair[192 * 4]), (5, 6));
}

#[test]
fn batch_keeps_barriers_and_rebinds_region_references_before_union() {
    let task = |id, pin, preset, region, ids: &[u64]| BatchTaskSpec {
        task_id: id,
        targeted_annotation_ids: vec![],
        pin_id: pin,
        preset,
        region,
        prompt: "第一张图".into(),
        references: ids.iter().copied().map(reference).collect(),
    };
    let free = PresetFlow::None;
    let a = Some([0, 0, 1, 1]);
    let b = Some([2, 0, 1, 1]);
    let groups = plan_batch_groups(&[
        task(1, 1, free, a, &[1]),
        task(2, 1, free, b, &[2, 1]),
        task(3, 1, PresetFlow::ExtractSubject, None, &[]),
        task(4, 1, free, a, &[1]),
        task(5, 1, free, None, &[2, 3, 4]),
        task(6, 1, free, b, &[5]),
        task(7, 2, free, b, &[5]),
        task(8, 1, free, a, &[1]),
    ]);
    assert_eq!(
        groups
            .iter()
            .map(|g| g.task_ids.clone())
            .collect::<Vec<_>>(),
        [vec![1, 2], vec![3], vec![4, 5], vec![6], vec![7], vec![8]]
    );
    assert_eq!(groups[0].references.len(), 2);
    let prompt = groups[0].prompt.as_ref().unwrap();
    assert!(prompt.contains("@r0001") && prompt.contains("@r0002"));
    let mask = groups[0].mask((3, 1)).unwrap().unwrap();
    assert_eq!((mask[3], mask[7], mask[11]), (0, 255, 0));
    assert!(groups[0].mask((1, 1)).is_err());
    assert!(groups[2].mask((3, 1)).unwrap().is_none());
}
