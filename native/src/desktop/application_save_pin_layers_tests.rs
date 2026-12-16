//! Real session serialization, managed sibling files and worker restore, without a desktop or profile.
#[path = "application_save_pin_layers_perf.rs"]
mod perf;

use super::{
    tests::{data, doc},
    Batch, Candidate, Data, FIELD,
};
use crate::{
    desktop::{
        application::{save_disk::Destination, smoke_session_fixture::Directory},
        session_candidate::PreparedRestore,
    },
    editor::{Editor, PreparedPinLayers},
    session_document::decode,
};
use otter_runtime::pin_layers::{Edit, Layer, LayerStack};
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

fn stack() -> LayerStack {
    let mut stack =
        LayerStack::from_base((4, 2), [2, 8, 30, 255].repeat(8).into(), "背景".into()).unwrap();
    stack.layers.push(Layer {
        id: 17,
        name: "半透明前景".into(),
        size: (2, 1),
        pixels: vec![0, 0, 0, 0, 7, 64, 112, 128].into(),
        offset: (-1, 1),
        visible: true,
        locked: false,
        opacity: 143,
    });
    stack.layers.push(Layer {
        id: 38,
        name: "hidden".into(),
        locked: true,
        visible: false,
        ..stack.layers[0].clone()
    });
    stack.selected = 17;
    stack
}

fn snapshot(stack: LayerStack, crop: bool) -> Data {
    let mut pin = doc("layered");
    let mut editor =
        PreparedPinLayers::compose(Editor::default().document_stamp(), stack, || false)
            .unwrap()
            .into_new_document();
    if crop {
        assert!(editor
            .crop_to(crate::crop_geometry::Rect {
                x: 1.,
                y: 0.,
                width: 2.,
                height: 2.
            })
            .unwrap());
    }
    pin.frame.x = -23;
    pin.frame.width = if crop { 4 } else { 8 };
    pin.frame.height = 4;
    pin.viewport.scale = 2.;
    pin.viewport.origin.x = if crop { -2. } else { 0. };
    pin.editor = editor.session_snapshot();
    assert!(editor.export_snapshot().pin_layers().is_none());
    data(vec![pin])
}

fn encode(data: Data, cancel: &AtomicBool) -> (Candidate, Batch) {
    let mut batch = Batch::default();
    let candidate = data.encode_with_resources(cancel, &mut batch).unwrap();
    (candidate, batch)
}

fn replacement(original: &[u8], stack: LayerStack, cancel: &AtomicBool) -> (Candidate, Batch) {
    // snapshot() starts a new workspace. A replacement must instead retain the
    // original workspace identity and coordinate space, as restore publication does.
    let saved = decode(original).unwrap();
    let mut changed = snapshot(stack, false);
    changed.original = original.to_vec().into();
    changed.projection_scope = saved.projection_scope.unwrap();
    changed.space = saved.coordinate_space.unwrap();
    let (candidate, batch) = encode(changed, cancel);
    let next = decode(&candidate.bytes).unwrap();
    assert_eq!(next.projection_scope, saved.projection_scope);
    assert_eq!(candidate.expected_revision, saved.revision);
    assert_eq!(next.revision, saved.revision + 1);
    (candidate, batch)
}

fn persist(path: &Path, cancel: &AtomicBool, crop: bool) -> Vec<u8> {
    let (candidate, batch) = encode(snapshot(stack(), crop), cancel);
    let staged = Destination::New(path.to_owned())
        .prepare(&candidate, batch, cancel)
        .unwrap();
    assert!(!path.exists());
    assert!(staged.is_for(&candidate));
    staged.commit(cancel).unwrap();
    let bytes = fs::read(path).unwrap();
    assert_eq!(bytes.as_slice(), candidate.bytes.as_ref());
    bytes
}

#[test]
fn pin_layer_session_restores_original_grid_hidden_pixels_and_editability() {
    let cancel = AtomicBool::new(false);
    for crop in [false, true] {
        let parent = Directory::new().unwrap();
        let store = parent.child(".otter-pin-layers").unwrap();
        let path = parent.target();
        let bytes = persist(&path, &cancel, crop);
        let wire: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(wire["documentSchemaVersion"], 2);
        assert!(wire["stickers"][0].get("src").is_none());
        assert_eq!(
            wire["stickers"][0][FIELD]["layers"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        // Two distinct resources and the writer lock, not one resource per layer.
        assert_eq!(fs::read_dir(store.path()).unwrap().count(), 3);
        let mut prepared = PreparedRestore::prepare_at(bytes, None, None, &path, &cancel).unwrap();
        let source = prepared.vector.candidate.images[0].source.as_ref().unwrap();
        let editor = &mut prepared.vector.vectors[0].1.editor;
        assert!(source.pixels.same_storage(&editor.layers().unwrap().base));
        assert!(!editor.undo());
        assert_eq!(editor.crop_view().is_some(), crop);
        assert_eq!(
            editor.layers().unwrap().base,
            stack().compose(|| false).unwrap()
        );
        let restored = editor.pin_layers().unwrap();
        assert_eq!((restored.size, restored.selected), ((4, 2), 17));
        assert_eq!(restored.layers.len(), 3);
        for (actual, expected) in restored.layers.iter().zip(stack().layers) {
            assert_eq!(actual.name, expected.name);
            assert_eq!(
                (actual.id, actual.offset, actual.size),
                (expected.id, expected.offset, expected.size)
            );
            assert_eq!(
                (actual.visible, actual.locked, actual.opacity),
                (expected.visible, expected.locked, expected.opacity)
            );
            assert_eq!(actual.pixels, expected.pixels);
        }
        assert!(restored.layers[0]
            .pixels
            .same_storage(&restored.layers[2].pixels));
        if crop {
            assert!(editor.reset_crop());
        }
        let moved = editor
            .pin_layers()
            .unwrap()
            .edited(Edit::Move(2, 0))
            .unwrap();
        assert!(editor.commit_pin_layers(
            PreparedPinLayers::compose(editor.document_stamp(), moved, || false).unwrap()
        ));
        assert_eq!(editor.pin_layers().unwrap().layers[1].offset, (1, 1));
        assert!(editor.undo());
        assert_eq!(editor.pin_layers().unwrap().layers[1].offset, (-1, 1));
    }
}

#[test]
fn pin_layer_session_rejects_bad_manifests_before_reading_any_files() {
    let cancel = AtomicBool::new(false);
    let (candidate, _) = encode(snapshot(stack(), false), &cancel);
    let wire: Value = serde_json::from_slice(&candidate.bytes).unwrap();
    for (field, value) in [
        ("/documentSchemaVersion", json!(1)),
        ("/otterNativeLayerFormat", json!(9)),
        ("/stickers/0/otterNativePinLayers/selected", json!(42)),
        ("/stickers/0/otterNativePinLayers/layers/0/id", json!(17)),
        (
            "/stickers/0/otterNativePinLayers/layers/0/sha256",
            json!("../outside"),
        ),
        (
            "/stickers/0/otterNativePinLayers/layers/1/offset",
            json!([65537, 0]),
        ),
        (
            "/stickers/0/otterNativePinLayers/layers/1/size",
            json!([16385, 1]),
        ),
        (
            "/stickers/0/otterNativePinLayers/size",
            json!([16384, 16384]),
        ),
        (
            "/stickers/0/otterNativePinLayers/layers",
            json!(vec![wire["stickers"][0][FIELD]["layers"][0].clone(); 65]),
        ),
    ] {
        let mut bad = wire.clone();
        *bad.pointer_mut(field).unwrap() = value;
        assert!(
            decode(&serde_json::to_vec(&bad).unwrap()).is_err(),
            "{field}"
        );
    }
    let mut over = wire;
    let manifest = &mut over["stickers"][0][FIELD];
    manifest["size"] = json!([8192, 8192]);
    // Admission counts one composite and each distinct source, not a second
    // temporary verification frame. This checks metadata only, without allocation.
    manifest["layers"][1]["size"] = json!([8192, 8191]);
    assert!(decode(&serde_json::to_vec(&over).unwrap()).is_ok());
    let manifest = &mut over["stickers"][0][FIELD];
    manifest["layers"][1]["size"] = json!([8192, 8192]);
    assert!(decode(&serde_json::to_vec(&over).unwrap()).is_err());
    let mut invalid = stack();
    invalid.layers[1].pixels = vec![255, 0, 0, 0, 0, 0, 0, 0].into();
    assert!(Batch::default().capture(&invalid, &cancel).is_err());
}

#[test]
fn pin_layer_missing_corrupt_or_unadmitted_resource_never_restores_a_partial_stack() {
    let cancel = AtomicBool::new(false);
    let parent = Directory::new().unwrap();
    let store = parent.child(".otter-pin-layers").unwrap();
    let path = parent.target();
    let bytes = persist(&path, &cancel, false);
    let wire: Value = serde_json::from_slice(&bytes).unwrap();
    let key = wire["stickers"][0][FIELD]["layers"][1]["sha256"]
        .as_str()
        .unwrap();
    let file = store.path().join(format!("{key}.pbgra"));
    let moved = store.path().join("unavailable");
    assert!(PreparedRestore::prepare(bytes.clone(), None, None, &cancel).is_err());
    fs::rename(&file, &moved).unwrap();
    for data in [None, Some(vec![0; 4]), Some(vec![0; 8])] {
        if let Some(data) = data {
            fs::write(&file, data).unwrap();
        }
        assert!(PreparedRestore::prepare_at(bytes.clone(), None, None, &path, &cancel).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn pin_layer_rollback_holds_writer_until_new_resources_are_retired() {
    let cancel = AtomicBool::new(false);
    let parent = Directory::new().unwrap();
    let store = parent.child(".otter-pin-layers").unwrap();
    let path = parent.target();
    let (candidate, batch) = encode(snapshot(stack(), false), &cancel);
    let staged = Destination::New(path.clone())
        .prepare(&candidate, batch, &cancel)
        .unwrap();
    let other = parent.path().join("other.json");
    let (_, competing) = encode(snapshot(stack(), false), &cancel);
    assert!(competing.publish(&other, &cancel).is_err());
    assert!(fs::read_dir(store.path()).unwrap().count() > 1);
    drop(staged);
    assert_eq!(fs::read_dir(store.path()).unwrap().count(), 1);
    assert!(store.path().join("writer.lock").is_file());
    persist(&other, &cancel, false);
}

#[test]
fn pin_layer_gc_protects_recovery_manual_saves_and_unknown_files() {
    use crate::desktop::session_asset_root::pin_store::prune_exclusive_checkpoint;
    let parent = Directory::new().unwrap();
    let store = parent.child(".otter-pin-layers").unwrap();
    let session = parent.path().join("workspace.json");
    fs::write(&session, b"{}").unwrap();
    let active = "a".repeat(64);
    let keys = std::collections::HashSet::from([active.clone()]);
    let live = store.path().join(format!("{active}.pbgra"));
    let old = store.path().join(format!("{}.pbgra", "b".repeat(64)));
    let unknown = store.path().join("notes.pbgra");
    for path in [&live, &old, &unknown] {
        fs::write(path, [1]).unwrap();
    }
    for name in [
        "workspace.json.otter-recovery-00000000-0000-0000-0000-000000000001.json",
        "other.session",
    ] {
        let sibling = parent.path().join(name);
        fs::write(&sibling, [2]).unwrap();
        prune_exclusive_checkpoint(&session, &keys);
        assert!(old.is_file());
        fs::remove_file(sibling).unwrap();
    }
    prune_exclusive_checkpoint(&session, &keys);
    assert!(!old.exists());
    assert!(live.is_file() && unknown.is_file());
}

#[test]
fn pin_layer_cancelled_replace_keeps_previous_manifest_and_resources_readable() {
    let cancel = AtomicBool::new(false);
    let parent = Directory::new().unwrap();
    let store = parent.child(".otter-pin-layers").unwrap();
    let path = parent.target();
    let original = persist(&path, &cancel, false);
    let (candidate, batch) = replacement(
        &original,
        stack().edited(Edit::Move(1, 0)).unwrap(),
        &cancel,
    );
    let staged = Destination::Replace(path.clone(), original.clone().into())
        .prepare(&candidate, batch, &cancel)
        .unwrap();
    let wire: Value = serde_json::from_slice(&original).unwrap();
    let key = wire["stickers"][0][FIELD]["layers"][1]["sha256"]
        .as_str()
        .unwrap();
    let pinned = store.path().join(format!("{key}.pbgra"));
    assert!(fs::OpenOptions::new().write(true).open(pinned).is_err());
    cancel.store(true, Ordering::Release);
    assert!(staged.commit(&cancel).is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
    cancel.store(false, Ordering::Release);
    let restored = PreparedRestore::prepare_at(original, None, None, &path, &cancel).unwrap();
    let stack = restored.vector.vectors[0].1.editor.pin_layers().unwrap();
    assert_eq!(stack.layers[1].offset, (-1, 1));
}

#[test]
fn pin_layer_collision_does_not_overwrite_prior_session_or_foreign_resource() {
    let cancel = AtomicBool::new(false);
    let parent = Directory::new().unwrap();
    let store = parent.child(".otter-pin-layers").unwrap();
    let path = parent.target();
    let original = persist(&path, &cancel, false);
    let mut next = stack();
    next.layers[1].pixels = vec![0, 0, 0, 0, 0, 0, 143, 143].into();
    let (candidate, batch) = replacement(&original, next, &cancel);
    let wire: Value = serde_json::from_slice(&candidate.bytes).unwrap();
    let key = wire["stickers"][0][FIELD]["layers"][1]["sha256"]
        .as_str()
        .unwrap();
    let collision = store.path().join(format!("{key}.pbgra"));
    fs::write(&collision, [3; 8]).unwrap();
    assert!(Destination::Replace(path.clone(), original.clone().into())
        .prepare(&candidate, batch, &cancel)
        .is_err());
    assert_eq!(fs::read(collision).unwrap(), [3; 8]);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(PreparedRestore::prepare_at(original, None, None, &path, &cancel).is_ok());
}

#[test]
fn pin_layer_workflow_requires_baking_and_does_not_forward_original_image_references() {
    let cancel = AtomicBool::new(false);
    let (candidate, _) = encode(snapshot(stack(), false), &cancel);
    let mut wire: Value = serde_json::from_slice(&candidate.bytes).unwrap();
    let window = &mut wire["stickers"][0];
    window["params"] =
        json!({"image_path":"data:image/png;base64,AAAA", "image_filename":"old.png"});
    window["filePath"] = json!("old.png");
    let saved = serde_json::to_vec(&wire).unwrap();
    let result = crate::session_document::workflow_snapshot::content::prepare(
        &saved,
        candidate.revision,
        &[],
        &cancel,
        |_, _, _| Ok("data:image/png;base64,BAAA".into()),
    )
    .unwrap();
    let node = &result.value()["nodes"][0]["data"];
    assert_eq!(node["src"], "data:image/png;base64,BAAA");
    assert!(node.get("filePath").is_none());
    assert!(node["params"].get("image_path").is_none());
    assert!(node["params"].get("image_filename").is_none());
    assert!(node.get(FIELD).is_none());
}
