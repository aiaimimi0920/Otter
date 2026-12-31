//! Decoded natural dimensions enter production layout; values come from old components and an actual Chromium baseline.
use super::*;
#[test]
fn inline_image_unavailable_has_layout_without_fake_natural_pixels() {
    let scene = Scene::parse(br#"{"id":"root","type":"column","children":[{"id":"image","type":"image","props":{"src":"data:image/png,bad","alt":"unavailable"}}]}"#).unwrap().with_image_availability(|_| false);
    let mut measure = NativeMeasure::new(&scene, base(), context(), [300., 180.]).unwrap();
    let prepared = measure.prepare(&scene, [300., 180.], context()).unwrap();
    let image = prepared
        .tree()
        .nodes()
        .iter()
        .find(|p| p.node.id() == "image")
        .expect("inline img remains present even without decoded pixels");
    assert_eq!(image.size[0], 300.);
    assert!(image.size[1] >= 16. && image.size[1] < 64.);
}
fn sizes(root: serde_json::Value) -> Vec<[f32; 2]> {
    let scene = Scene::parse(&serde_json::to_vec(&root).unwrap()).unwrap();
    let images = [("image".into(), [80, 40]), ("second".into(), [80, 40])].into();
    let mut measure =
        NativeMeasure::with_images(&scene, base(), context(), [300., 180.], images).unwrap();
    let prepared = measure.prepare(&scene, [300., 180.], context()).unwrap();
    assert!(prepared.passes() <= 8);
    prepared
        .tree()
        .nodes()
        .iter()
        .filter(|p| p.node.kind() == Kind::Image)
        .map(|p| p.size)
        .collect()
}
#[test]
fn surface_image_fractional_logical_size_survives_measurement_and_reflow() {
    let scene = Scene::parse(br#"{"id":"root","type":"column","layout":{"alignItems":"start"},"children":[{"id":"image","type":"image","layout":{"width":25}}]}"#).unwrap();
    let mut measure = NativeMeasure::with_image_sizes(
        &scene,
        base(),
        context(),
        [300., 180.],
        [("image".into(), [2.5, 1.5])].into(),
    )
    .unwrap();
    for available in [[300., 180.], [40., 180.], [300., 180.]] {
        let prepared = measure.prepare(&scene, available, context()).unwrap();
        let image = prepared
            .tree()
            .nodes()
            .iter()
            .find(|p| p.node.id() == "image")
            .unwrap();
        assert_eq!(image.size, [25., 15.]);
    }
    for size in [
        [f32::NAN, 1.],
        [f32::from_bits(1); 2],
        [f32::INFINITY, 1.],
        [0., 1.],
        [-0.5, 1.],
        [16384.5, 1.],
    ] {
        assert!(NativeMeasure::with_image_sizes(
            &scene,
            base(),
            context(),
            [300., 180.],
            [("image".into(), size)].into()
        )
        .is_err());
    }
}
fn case(kind: &str, root: serde_json::Value, image: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"id":"root","type":kind,"layout":root,"children":[{"id":"image","type":"image","layout":image}]})
}
#[test]
fn surface_image_measure_matches_browser_column_baseline() {
    for (width, height, image, expected) in [
        (300, 180, serde_json::json!({}), [300., 150.]),
        (300, 180, serde_json::json!({"width":160}), [160., 80.]),
        (300, 180, serde_json::json!({"height":80}), [300., 80.]),
        (
            300,
            180,
            serde_json::json!({"width":120,"height":120}),
            [120., 120.],
        ),
        (40, 180, serde_json::json!({}), [40., 20.]),
        (300, 20, serde_json::json!({}), [300., 20.]),
        (
            300,
            180,
            serde_json::json!({"width":160,"padding":4}),
            [160., 84.],
        ),
    ] {
        assert_eq!(
            sizes(case(
                "column",
                serde_json::json!({"width":width,"height":height}),
                image
            )),
            vec![expected]
        );
    }
}
#[test]
fn surface_image_measure_matches_browser_row_and_auto_parent() {
    for (image, expected) in [
        (serde_json::json!({}), [300., 180.]),
        (serde_json::json!({"height":80}), [160., 80.]),
        (serde_json::json!({"width":160}), [160., 180.]),
        (serde_json::json!({"maxHeight":60}), [120., 60.]),
    ] {
        assert_eq!(
            sizes(case(
                "row",
                serde_json::json!({"width":300,"height":180}),
                image
            )),
            vec![expected]
        );
    }
    assert_eq!(
        sizes(case(
            "column",
            serde_json::json!({"width":300}),
            serde_json::json!({})
        )),
        vec![[300., 150.]]
    );
    for kind in ["row", "column"] {
        assert_eq!(
            sizes(case(
                kind,
                serde_json::json!({"width":300,"height":180,"align":"center"}),
                serde_json::json!({})
            )),
            vec![[80., 40.]]
        );
    }
}
#[test]
fn surface_image_measure_auto_minimum_does_not_squash_two_images() {
    let mut root = case(
        "column",
        serde_json::json!({"width":300,"height":180}),
        serde_json::json!({}),
    );
    root["children"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"id":"second","type":"image"}));
    assert_eq!(sizes(root), vec![[300., 150.], [300., 150.]]);
}
#[test]
fn surface_image_measure_absolute_percentages_use_padding_box() {
    for (mut image, expected) in [
        (serde_json::json!({"width":"50%"}), [150., 75.]),
        (serde_json::json!({"height":"50%"}), [180., 90.]),
        (
            serde_json::json!({"width":"50%","height":"50%"}),
            [150., 90.],
        ),
        (
            serde_json::json!({"width":"50%","padding":"10%"}),
            [150., 105.],
        ),
    ] {
        image["position"] = "absolute".into();
        image["left"] = 0.into();
        image["top"] = 0.into();
        assert_eq!(
            sizes(case(
                "column",
                serde_json::json!({"position":"relative","width":300,"height":180,"padding":20}),
                image
            )),
            vec![expected]
        );
    }
}
#[test]
fn surface_image_measure_requires_current_dimensions_and_resets_feedback() {
    let scene = Scene::parse(
        br#"{"id":"root","type":"column","children":[{"id":"image","type":"image"}]}"#,
    )
    .unwrap();
    assert!(NativeMeasure::new(&scene, base(), context(), [300., 180.]).is_err());
    for dimensions in [[0, 40], [80, 0], [16385, 1], [16384, 16384]] {
        assert!(NativeMeasure::with_images(
            &scene,
            base(),
            context(),
            [300., 180.],
            [("image".into(), dimensions)].into()
        )
        .is_err());
    }
    let mut measure = NativeMeasure::with_images(
        &scene,
        base(),
        context(),
        [300., 180.],
        [("image".into(), [80, 40])].into(),
    )
    .unwrap();
    for size in [[300., 180.], [40., 180.], [300., 180.]] {
        let prepared = measure.prepare(&scene, size, context()).unwrap();
        assert_eq!(prepared.tree().nodes()[1].size, [size[0], size[0] / 2.]);
    }
}
