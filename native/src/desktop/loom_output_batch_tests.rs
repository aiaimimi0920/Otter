//! Atomic multiport delivery/primary-output selection; no window publication or remote-lease operations.
use super::*;
use base64::Engine;
use serde_json::json;

#[test]
fn encoded_art_result_saves_exact_bytes_and_never_admits_preview_or_overwrite() {
    use crate::desktop::{
        export::codec::{Format, Source},
        loom_result_state::Results,
        Apartment,
    };
    let cancel = AtomicBool::new(false);
    let _apartment = Apartment::new().unwrap();
    let image = Image {
        width: 2,
        height: 1,
        pixels: vec![10, 20, 30, 255, 0, 0, 64, 128].into(),
    };
    let source = Source {
        image,
        editor: Default::default(),
        style: Default::default(),
        opacity: 1.,
    };
    let id = crate::desktop::document_state::new_unit_id().unwrap();
    let root = std::env::temp_dir();
    let mut results = Results::new(id.clone());
    for (generation, (format, mime, extension, wrong_mime)) in [
        (Format::Png, "image/png", "png", "image/jpeg"),
        (Format::Jpeg(82), "image/jpeg", "jpeg", "image/png"),
    ]
    .into_iter()
    .enumerate()
    {
        let bytes = source.encode(format, &cancel).unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(&*bytes);
        let descriptor = |mime| {
            json!({"kind":"inline_resource","encodedFile":true,
                                       "mime":mime,"dataBase64":data})
        };
        for invalid in [
            json!({"output":descriptor(wrong_mime)}),
            json!({"output":descriptor(mime),"extra":descriptor(mime)}),
            json!({"output":{"kind":"value","value":0,"encodedFile":true}}),
        ] {
            assert!(decode(&invalid, None, &cancel).is_err());
        }
        let outputs = json!({"output":descriptor(mime)});
        let request = crate::graph_requests::Request {
            id: id.clone(),
            generation: generation as u64 + 1,
        };
        results.begin(request.clone());
        results
            .preview(&request, 1, decode(&outputs, None, &cancel).unwrap())
            .unwrap();
        assert!(results.encoded_file().is_none());
        results
            .finish(&request, decode(&outputs, None, &cancel).unwrap())
            .unwrap();
        let file = results.encoded_file().unwrap();
        let path = root.join(format!("otter-encoded-art-{id}.{extension}"));
        let wrong = path.with_extension("webp");
        assert!(file.save(&wrong, &cancel).is_err() && !wrong.exists());
        assert!(file.save(&path, &AtomicBool::new(true)).is_err() && !path.exists());
        file.save(&path, &cancel).unwrap();
        assert!(file.save(&path, &cancel).is_err());
        assert_eq!(std::fs::read(&path).unwrap().as_slice(), &*bytes);
        std::fs::remove_file(path).unwrap();
    }
    let request = crate::graph_requests::Request { id, generation: 3 };
    results.begin(request.clone());
    assert!(results.encoded_file().is_none());
    assert!(results.cancel(&request));
    assert!(results.encoded_file().is_none());
}

#[test]
fn primary_selection_preserves_main_priority_and_null_values() {
    let mut outputs = json!({"alpha":{"kind":"value","value":null},"image":{"kind":"value","value":3},
        "output":{"kind":"value","value":2},"output_image":{"kind":"value","value":1}});
    for expected in ["output_image", "output", "image", "alpha"] {
        let batch = decode(&outputs, None, &AtomicBool::new(false)).unwrap();
        assert_eq!(batch.primary().name, expected);
        if expected == "alpha" {
            assert!(matches!(batch.primary().value, Output::Value(Value::Null)));
        }
        outputs.as_object_mut().unwrap().remove(expected);
    }
}
#[test]
fn real_image_and_structured_values_are_delivered_together_without_mutating_wire() {
    let cancel = AtomicBool::new(false);
    let input = super::super::loom_inline::prepare(
        1,
        1,
        vec![10, 20, 30, 255].into(),
        &crate::editor::Editor::default(),
        &cancel,
    )
    .unwrap();
    let crate::loom_art_wire::Input::InlinePng { base64, .. } = input.descriptor() else {
        panic!("png");
    };
    let outputs = json!({"output_image":{"kind":"inline_resource","mime":"image/png","dataBase64":base64},
        "text":{"kind":"value","value":{"items":[1,false,"中文"]}}});
    let before = outputs.clone();
    let batch = decode(&outputs, None, &cancel).unwrap();
    assert_eq!(batch.ports.len(), 2);
    let Output::Image(image) = &batch.primary().value else {
        panic!("image");
    };
    assert_eq!(&*image.pixels, &[10, 20, 30, 255]);
    assert_eq!(outputs, before);
    assert!(
        matches!(&batch.ports[1].value,Output::Value(value) if value==&outputs["text"]["value"])
    );
    let mut invalid = outputs.clone();
    invalid["zzz"] = json!({"kind":"resource"});
    assert!(matches!(
        decode(&invalid, None, &cancel),
        Err(Error::Unsupported)
    ));
    assert_eq!(invalid["output_image"], outputs["output_image"]);
}
#[test]
fn invalid_batches_and_cancellation_never_return_partial_results() {
    let cancel = AtomicBool::new(false);
    for outputs in [
        json!({}),
        json!([]),
        json!({"":{"kind":"value","value":1}}),
        json!({"output":{"kind":"value"}}),
    ] {
        assert!(matches!(
            decode(&outputs, None, &cancel),
            Err(Error::InvalidOutputs)
        ));
    }
    let outputs = json!({"output":{"kind":"value","value":1}});
    let candidates = json!({"items":vec![Value::Null;65]});
    assert!(matches!(
        decode(&outputs, Some(&candidates), &cancel),
        Err(Error::InvalidCandidates)
    ));
    assert!(matches!(
        decode(&outputs, None, &AtomicBool::new(true)),
        Err(Error::Cancelled)
    ));
    let map = (0..129)
        .map(|index| (index.to_string(), json!({"kind":"value","value":index})))
        .collect();
    assert!(matches!(
        decode(&Value::Object(map), None, &cancel),
        Err(Error::InvalidOutputs)
    ));
}
