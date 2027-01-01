//! Offline boundary tests: inspect the actual planner, generator and verifier requests.
use crate::{
    ai_flow_contract::{plan_batch_groups, BatchTaskSpec, FlowOutcome, PresetFlow, RefBinding},
    ai_flow_polish::parse_plan,
    ai_flow_scene::*,
    ai_flow_verify::{run_flow_with, FlowRequest},
    device_request_cancel::Cancel,
    image_decode::Image,
    loom_image_task::{DecodedPlane, Fault, RawOutput},
};
use serde_json::{json, Value};
use zeroize::Zeroizing;
use ControlCategory::*;

fn image(c: u8) -> Image {
    Image {
        width: 8,
        height: 4,
        pixels: [c, 0, 0, 255].repeat(32).into(),
    }
}
fn generated(images: Vec<Image>) -> RawOutput {
    RawOutput {
        images: images
            .into_iter()
            .map(|image| {
                let opaque = image.pixels.chunks_exact(4).all(|p| p[3] == 255);
                DecodedPlane {
                    image,
                    opaque,
                    has_alpha: !opaque,
                }
            })
            .collect(),
    }
}
fn control(tool: &str, category: ControlCategory) -> SceneControlSpec {
    SceneControlSpec {
        annotation_id: tool.into(),
        tool: tool.into(),
        category,
        targeted: true,
        color_hex: "#ff3b30".into(),
        bounds: [1, 1, 3, 2],
        filled: false,
        has_arrow: category == Pointer,
        endpoints: (category == Pointer).then_some([[1, 1], [4, 3]]),
        waypoints: if category == Trajectory {
            vec![[1, 1], [2, 2], [4, 3]]
        } else {
            vec![]
        },
        text: (category == TextNote).then(|| "改成霓虹灯".into()),
        serial_number: (category == SerialBadge).then_some(1),
        pointer_tip: None,
        magnifier_zoom_pct: None,
    }
}
fn request(controls: Vec<SceneControlSpec>, prompt: &str) -> FlowRequest {
    let mut mask = vec![255; 128];
    mask[9 * 4 + 3] = 0;
    FlowRequest {
        base_image: image(1),
        composited_guide: Some(image(2)),
        scene_manifest: SceneManifest {
            canvas_size: (8, 4),
            controls,
            ..Default::default()
        },
        references: vec![],
        mask: Some(mask.into()),
        prompt: Zeroizing::new(prompt.to_owned()),
        preset: PresetFlow::None,
        polish_enabled: true,
        reviewed: true,
    }
}
fn plan(ids: &[&str], masked: bool) -> Value {
    json!({"image_request":{"optimized_prompt":"Edit only the specified objects","use_1k_grid":true,
        "transparent_background":false,"use_mask":masked,"base_plane":"clean","include_guide_reference":true},
        "post_flow":{"action":"replace_canvas","expected_count":1,"require_transparent_foreground":false,
        "consume_annotation_ids":ids,"consume_translation_overlay":false}})
}
fn pass() -> String {
    json!({"pass":true,"reason":"ok","corrected_prompt":""}).to_string()
}

#[test]
fn roi_uses_clean_pixels_locator_and_only_restores_protected_pixels() {
    let req = request(
        vec![control("rectangle", RoiShape)],
        "将矩形内的物体变成动漫风格",
    );
    let mut calls = 0;
    let result = run_flow_with(
        req,
        4,
        &Cancel::new(),
        |raw| {
            assert_eq!(raw.image.pixels, image(1).pixels);
            assert_eq!(raw.references[0].pixels, image(2).pixels);
            assert!(
                raw.prompt.contains("Visual Locator Guide (input #2)")
                    && raw.prompt.contains("NEVER copy")
            );
            assert!(raw.mask.is_some());
            Ok(generated(vec![image(9)]))
        },
        |chat| {
            calls += 1;
            assert_eq!(chat.images[0].pixels, image(1).pixels);
            if calls == 1 {
                assert_eq!(chat.images.len(), 2);
                assert_eq!(chat.images[1].pixels, image(2).pixels);
                let scene: Value =
                    serde_json::from_str(chat.user_prompt.split_once("SceneManifest: ").unwrap().1)
                        .unwrap();
                let c = &scene["controls"][0];
                assert_eq!(c["tool"], "rectangle");
                assert_eq!(c["targeted"], true);
                assert_eq!(c["bounds"], json!([1, 1, 3, 2]));
                assert_eq!(c["color_hex"], "#ff3b30");
                assert!(chat.system_prompt.contains("candidate_mask_available=true"));
                Ok(plan(&["rectangle"], true).to_string())
            } else {
                assert!(chat.user_prompt.contains("rectangle"));
                Ok(pass())
            }
        },
    )
    .unwrap();
    assert_eq!(calls, 2);
    assert_eq!(result.cleanup.consume_annotation_ids, ["rectangle"]);
    assert!(result.cleanup.region_clipped);
    let FlowOutcome::CanvasEdit { edited } = result.outcome else {
        panic!()
    };
    assert_eq!((edited.pixels[36], edited.pixels[0]), (9, 1));
}

fn translation() -> TranslationManifest {
    TranslationManifest {
        mode: "inpaint".into(),
        blocks: vec![TranslationBlockSpec {
            index: 0,
            rect: [2, 1, 5, 2],
            source_text: "Worker pool".into(),
            translated_text: "工作线程池".into(),
        }],
    }
}

#[test]
fn translation_mounts_registered_repair_and_transparent_typeset_layer() {
    let mut req = request(vec![], "将翻译美化并作为独立图层");
    req.scene_manifest.translation = Some(translation());
    let mut p = plan(&[], false);
    p["post_flow"] = json!({"action":"mount_scene_layers","expected_count":2,"require_transparent_foreground":true,
        "consume_translation_overlay":true});
    let mut planning = true;
    let result = run_flow_with(
        req,
        4,
        &Cancel::new(),
        |raw| {
            assert_eq!(raw.image.pixels, image(1).pixels);
            assert_eq!(raw.references[0].pixels, image(2).pixels);
            assert!(raw.mask.is_none());
            let mut text = image(0);
            let px = text.pixels.as_mut_unique().unwrap();
            px.fill(0);
            px[40..44].copy_from_slice(&[42, 0, 0, 255]);
            Ok(generated(vec![image(8), text]))
        },
        |chat| {
            if std::mem::take(&mut planning) {
                for value in ["Worker pool", "工作线程池", "[2,1,5,2]"] {
                    assert!(chat.user_prompt.contains(value));
                }
                assert!(
                    chat.system_prompt.contains("translated_text")
                        && chat.system_prompt.len() <= 8192
                );
                Ok(p.to_string())
            } else {
                assert_eq!(chat.images.len(), 3);
                Ok(pass())
            }
        },
    )
    .unwrap();
    let FlowOutcome::SceneLayers {
        background,
        foregrounds,
    } = result.outcome
    else {
        panic!()
    };
    assert_eq!(background.pixels, image(8).pixels);
    assert_eq!(foregrounds.len(), 1);
    assert_eq!(
        (foregrounds[0].pixels[3], foregrounds[0].pixels[40]),
        (0, 42)
    );
    assert!(result.cleanup.consume_translation_overlay && !result.cleanup.region_clipped);
}

#[test]
fn pointer_trajectory_and_callouts_can_edit_beyond_the_candidate_mask() {
    for (tool, category) in [
        ("arrow", Pointer),
        ("bezier", Trajectory),
        ("serial", SerialBadge),
        ("text", TextNote),
    ] {
        for enabled in [true, false] {
            let mut req = request(vec![control(tool, category)], "按标注修改终点");
            req.polish_enabled = enabled;
            let mut planning = true;
            let result = run_flow_with(
                req,
                4,
                &Cancel::new(),
                |raw| {
                    assert!(raw.mask.is_none(), "{tool}");
                    let graphic = !enabled && category == TextNote;
                    assert_eq!(raw.image.pixels[0], if graphic { 2 } else { 1 });
                    assert_eq!(raw.references.len(), usize::from(!graphic));
                    Ok(generated(vec![image(7)]))
                },
                |chat| {
                    assert!(enabled);
                    if std::mem::take(&mut planning) {
                        let field = match category {
                            Pointer => "endpoints",
                            Trajectory => "waypoints",
                            SerialBadge => "serial_number",
                            _ => "改成霓虹灯",
                        };
                        assert!(chat.user_prompt.contains(field));
                        Ok(plan(&[tool], false).to_string())
                    } else {
                        Ok(pass())
                    }
                },
            )
            .unwrap();
            assert!(!result.cleanup.region_clipped);
            assert_eq!(result.cleanup.consume_annotation_ids, [tool]);
            let FlowOutcome::CanvasEdit { edited } = result.outcome else {
                panic!()
            };
            assert_eq!(edited.pixels[124], 7);
        }
    }
}

#[test]
fn brush_sketch_and_erase_choose_different_planes_and_consume_once() {
    for sketch in [true, false] {
        let req = request(
            vec![control("brush", FreehandBrush)],
            if sketch {
                "把草稿细化成写实猫咪"
            } else {
                "擦除涂抹区域"
            },
        );
        let mut p = plan(&["brush", "brush"], false);
        if sketch {
            p["image_request"]["base_plane"] = json!("composited");
            p["post_flow"]["consume_annotation_ids"] = json!([]);
        }
        let base = if sketch { 2 } else { 1 };
        let mut planning = true;
        let result = run_flow_with(
            req,
            4,
            &Cancel::new(),
            |raw| {
                assert_eq!(raw.image.pixels[0], base);
                assert_eq!(raw.references.len(), usize::from(!sketch));
                Ok(generated(vec![image(5)]))
            },
            |chat| {
                if std::mem::take(&mut planning) {
                    Ok(p.to_string())
                } else {
                    assert_eq!(chat.images[0].pixels[0], base);
                    Ok(pass())
                }
            },
        )
        .unwrap();
        assert_eq!(result.cleanup.consume_annotation_ids, ["brush"]);
    }
}

#[test]
fn cleanup_whitelists_visible_ids_and_mask_contract_cannot_be_forged() {
    let mut scene = request(
        vec![
            control("brush", FreehandBrush),
            control("serial", SerialBadge),
        ],
        "x",
    )
    .scene_manifest
    .with_targeted_ids(&[]);
    let mut p = plan(
        &[
            "blur",
            "serial",
            "mosaic",
            "unknown",
            "serial",
            "solid_mask",
        ],
        false,
    );
    p["post_flow"]["consume_translation_overlay"] = json!(true);
    let parse = |p: &Value, preset, mask, scene: &SceneManifest| {
        parse_plan(&p.to_string(), preset, mask, scene)
    };
    let a = parse(&p, PresetFlow::None, true, &scene).unwrap();
    assert_eq!(a.post_flow.consume_annotation_ids, ["serial"]);
    assert!(!a.post_flow.consume_translation_overlay);
    assert!(parse(&p, PresetFlow::MaskRedraw, true, &scene).is_err());
    assert!(parse(&plan(&[], true), PresetFlow::None, false, &scene).is_err());
    let mut invalid = plan(&[], true);
    invalid["post_flow"]["action"] = json!("spawn_independent_pins");
    assert!(parse(&invalid, PresetFlow::None, true, &scene).is_err());
    p["image_request"]["base_plane"] = json!("composited");
    scene.translation = Some(translation());
    let baked = parse(&p, PresetFlow::None, true, &scene).unwrap();
    assert_eq!(baked.post_flow.consume_annotation_ids, ["serial", "brush"]);
    assert!(
        baked.post_flow.consume_translation_overlay && !baked.image_request.include_guide_reference
    );
    let empty = parse(&p, PresetFlow::None, true, &SceneManifest::default()).unwrap();
    assert_eq!(empty.image_request.base_plane, BasePlane::Clean);
    assert!(
        !empty.image_request.include_guide_reference
            && empty.post_flow.consume_annotation_ids.is_empty()
    );
}

#[test]
fn direct_fallback_respects_selected_tools_and_translation_presets() {
    let mut scene = request(
        vec![
            control("a", Spotlight),
            control("b", Highlighter),
            control("c", FreehandBrush),
        ],
        "x",
    )
    .scene_manifest;
    let roi = scene.with_targeted_ids(&["a".into(), "b".into()]);
    assert!(roi.targeted_are_pure_closed_roi());
    let (base, guide, mask, c) = roi.direct_fallback(PresetFlow::None, true);
    assert_eq!((base, guide, mask), (BasePlane::Clean, true, true));
    assert_eq!(c.consume_annotation_ids, ["a", "b"]);
    let (base, guide, mask, _) = scene.direct_fallback(PresetFlow::MaskRedraw, true);
    assert_eq!((base, guide, mask), (BasePlane::Clean, true, true));
    scene.translation = Some(translation());
    for preset in [
        PresetFlow::SplitLayers { count: 2 },
        PresetFlow::ExtractAndFill,
    ] {
        let (base, guide, mask, c) = scene.direct_fallback(preset, true);
        assert_eq!((base, guide, mask), (BasePlane::Clean, true, false));
        assert!(c.consume_translation_overlay && c.consume_annotation_ids.is_empty());
    }
    let (base, guide, mask, c) = scene
        .with_targeted_ids(&[])
        .direct_fallback(PresetFlow::None, true);
    assert_eq!((base, guide, mask), (BasePlane::Composited, false, false));
    assert_eq!(c.consume_annotation_ids, ["a", "b", "c"]);
    assert!(c.consume_translation_overlay);
}

#[test]
fn guide_slots_preserve_all_user_references_and_reject_wrong_grids() {
    for n in [2, 4] {
        let mut req = request(vec![control("arrow", Pointer)], "@r0001");
        req.references = (1..=n)
            .map(|i| {
                (
                    RefBinding {
                        uid: format!("@r{i:04}"),
                        label: String::new(),
                    },
                    image(i as u8 + 10),
                )
            })
            .collect();
        let mut planning = true;
        run_flow_with(
            req,
            4,
            &Cancel::new(),
            |raw| {
                assert_eq!(raw.references.len(), n + usize::from(n < 4));
                assert_eq!(raw.references[0].pixels[0], 11);
                assert!(raw.prompt.contains("(input #2)"));
                assert_eq!(
                    raw.prompt.contains("Visual Locator Guide (input #4)"),
                    n < 4
                );
                Ok(generated(vec![image(9)]))
            },
            |chat| {
                if std::mem::take(&mut planning) {
                    assert_eq!(chat.images.len(), n + 2);
                    assert_eq!(chat.images[2].pixels[0], 11);
                    assert!(chat.user_prompt.contains("(input #3)"));
                    Ok(plan(&["arrow"], false).to_string())
                } else {
                    Ok(pass())
                }
            },
        )
        .unwrap();
    }
    let mut req = request(vec![], "x");
    let guide = req.composited_guide.as_mut().unwrap();
    (guide.width, guide.height) = (4, 8);
    assert!(matches!(
        run_flow_with(req, 4, &Cancel::new(), |_| panic!(), |_| panic!()),
        Err(Fault::Invalid)
    ));
}

#[test]
fn removing_only_the_guide_is_not_a_valid_edit() {
    let mut req = request(vec![control("arrow", Pointer)], "move");
    req.polish_enabled = false;
    let mut calls = 0;
    let result = run_flow_with(
        req,
        4,
        &Cancel::new(),
        |raw| {
            calls += 1;
            Ok(generated(vec![raw.image]))
        },
        |_| panic!(),
    );
    assert_eq!(calls, 2);
    assert!(matches!(result, Err(Fault::Invalid)));
}

#[test]
fn merged_batches_union_target_ids_without_mutating_the_capture() {
    let task = |id, ids: Vec<&str>| BatchTaskSpec {
        task_id: id,
        pin_id: 1,
        preset: PresetFlow::None,
        prompt: "edit".into(),
        references: vec![],
        targeted_annotation_ids: ids.into_iter().map(String::from).collect(),
        region: Some([0, 0, 1, 1]),
    };
    let plans = plan_batch_groups(&[task(1, vec!["a", "b"]), task(2, vec!["b", "c"])]);
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].targeted_annotation_ids, ["a", "b", "c"]);
}
