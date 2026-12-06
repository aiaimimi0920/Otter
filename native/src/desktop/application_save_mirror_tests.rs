//! Restore actual PNG/legacy mainline documents and save repeatedly: retain orientation and materialize pixels only once.
use super::*;
use crate::{desktop::session_candidate, editor::MirrorState, raster_flip::Axis};

fn pixels(values: [u8; 8]) -> Vec<u8> {
    values.into_iter().flat_map(|v| [v, v, v, 255]).collect()
}

fn prepare(bytes: Vec<u8>) -> session_candidate::VectorCandidate {
    let cancel = AtomicBool::new(false);
    let candidate = session_candidate::prepare(bytes, None, &cancel).unwrap();
    session_candidate::VectorCandidate::prepare(candidate, &cancel).unwrap()
}
fn save(editor: Editor, original: Vec<u8>) -> Vec<u8> {
    let mut document = doc("mirror");
    document.frame.width = 4;
    document.frame.height = 2;
    document.editor = editor;
    let frame = document.editor.visible_frame().unwrap();
    document.viewport = crate::viewport::Viewport {
        scale: 1.0,
        origin: crate::viewport::Point {
            x: -frame.x as f32,
            y: -frame.y as f32,
        },
    };
    let mut snapshot = data(vec![document]);
    // Repeated saves must retain the same workspace scope, matching the active Application snapshot contract.
    if let Some(scope) = crate::session_document::decode(&original)
        .unwrap()
        .projection_scope
    {
        snapshot.projection_scope = scope;
    }
    snapshot.original = original.into();
    snapshot
        .encode(&AtomicBool::new(false))
        .unwrap()
        .bytes
        .to_vec()
}
#[test]
fn legacy_and_native_mirror_pressed_survive_repeated_real_save_restore_and_workflow_bake() {
    let _apartment = crate::desktop::Apartment::new().unwrap();
    let cancel = AtomicBool::new(false);
    let data_url = |colors| {
        let image = crate::desktop::image::Image {
            width: 4,
            height: 2,
            pixels: pixels(colors).into(),
        };
        let png = crate::desktop::export::png_raw(&image, &cancel).unwrap();
        crate::loom_base64::encode_png_data_url(&png, &cancel).unwrap()
    };
    let base_url = data_url([1, 2, 3, 4, 5, 6, 7, 8]);
    // Existing legacy annotation pixels and vectors already have their saved orientation.
    let annotation_url = data_url([11, 12, 13, 14, 15, 16, 17, 18]);
    let legacy_annotations = pixels([11, 12, 13, 14, 15, 16, 17, 18]);
    let annotations = pixels([14, 13, 12, 11, 18, 17, 16, 15]);
    let point = |x, y| crate::viewport::Point { x, y };
    for (x, y, first_base, next_base) in [
        (
            true,
            false,
            [4, 3, 2, 1, 8, 7, 6, 5],
            [1, 2, 3, 4, 5, 6, 7, 8],
        ),
        (
            false,
            true,
            [5, 6, 7, 8, 1, 2, 3, 4],
            [8, 7, 6, 5, 4, 3, 2, 1],
        ),
        (
            true,
            true,
            [8, 7, 6, 5, 4, 3, 2, 1],
            [5, 6, 7, 8, 1, 2, 3, 4],
        ),
    ] {
        let mut bytes = serde_json::to_vec(&serde_json::json!({"stickers":[{
            "id":"mirror","x":10,"y":20,"w":4,"h":2,"src":base_url.as_str(),
            "rasterizedAnnotationLayerSrc":annotation_url.as_str(),
            "imageEditState":{"flippedX":x,"flippedY":y,"future":42},
            "annotationState":{"serialCounter":0,"elements":[{"id":"line","type":"line","zIndex":0,
                "points":[{"x":1,"y":1},{"x":2,"y":1}],"style":{"width":1,"color":"#fff"}}]}
        }],"links":[]}))
        .unwrap();
        let mut prepared = prepare(bytes.clone());
        let mut expected = MirrorState { x, y };
        let mut source = prepared.vectors.remove(0).1.editor;
        assert_eq!(source.mirror_state(), expected);
        assert_eq!(&source.layers().unwrap().base[..], pixels(first_base));
        assert_eq!(
            &source.layers().unwrap().annotations.as_ref().unwrap()[..],
            legacy_annotations
        );
        assert_eq!(
            source.elements()[0].points,
            [point(1.0, 1.0), point(2.0, 1.0)]
        );
        let plan = source
            .prepare_flip(Axis::Horizontal, |_| unreachable!())
            .unwrap()
            .unwrap()
            .compute(|| false)
            .unwrap();
        assert!(source.commit_raster_refresh(plan).unwrap());
        expected.x = !expected.x;
        let base = pixels(next_base);
        let points = [point(3.0, 1.0), point(2.0, 1.0)];
        assert_eq!(&source.layers().unwrap().base[..], base);
        assert_eq!(
            &source.layers().unwrap().annotations.as_ref().unwrap()[..],
            annotations
        );
        assert_eq!(source.elements()[0].points, points);
        bytes = save(source, bytes);
        for _ in 0..3 {
            let value: Value = serde_json::from_slice(&bytes).unwrap();
            let state = &value["stickers"][0]["imageEditState"];
            assert_eq!(state["flippedX"], false);
            assert_eq!(state["flippedY"], false);
            assert_eq!(state["future"], 42);
            assert_eq!(
                state["otterNativeMaterializedMirror"],
                serde_json::to_value(expected).unwrap()
            );
            let mut prepared = prepare(bytes.clone());
            let editor = &prepared.vectors[0].1.editor;
            assert_eq!(editor.mirror_state(), expected);
            assert_eq!(&editor.layers().unwrap().base[..], base);
            assert_eq!(
                &editor.layers().unwrap().annotations.as_ref().unwrap()[..],
                annotations
            );
            assert_eq!(editor.elements()[0].points, points);
            let baked = prepared.bake_source_png(&id("mirror"), &cancel).unwrap();
            let actual = crate::desktop::export::decode_png(baked.to_vec());
            assert_eq!((actual.width, actual.height), (4, 2));
            // An independent raster layer covers the base image; new UI metadata must not flip its first pixel again.
            assert_eq!(&actual.pixels[..4], &annotations[..4]);
            bytes = save(prepared.vectors.remove(0).1.editor, bytes);
        }
    }
}
#[test]
fn invalid_mirror_record_is_rejected_before_publishing_a_session() {
    let source = |x: Value| {
        serde_json::to_vec(&serde_json::json!({"stickers":[{
        "id":"mirror","x":10,"y":20,"w":4,"h":2,
        "imageEditState":{"otterNativeMaterializedMirror":{"x":x,"y":false}}
    }],"links":[]}))
        .unwrap()
    };
    let valid = prepare(source(Value::Bool(true)));
    assert_eq!(
        valid.vectors[0].1.editor.mirror_state(),
        MirrorState { x: true, y: false }
    );
    let Err(error) =
        session_candidate::prepare(source("true".into()), None, &AtomicBool::new(false))
    else {
        panic!("string mirror flag was accepted");
    };
    assert_eq!(error.code(), windows::Win32::Foundation::E_INVALIDARG);
    assert_eq!(error.message(), "Invalid materialized mirror state");
}
