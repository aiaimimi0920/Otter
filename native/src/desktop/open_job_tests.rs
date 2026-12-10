//! Background-task/revision-guard tests show no file dialogs and touch no real user data.
use super::*;
use crate::desktop::canvas::Canvas;
use crate::{editor::Tool, viewport::Point};

#[test]
fn worker_reservation_rollback_and_cancellation_release_buffers() {
    let image = super::super::image::Image {
        width: 2,
        height: 2,
        pixels: vec![255; 16].into(),
    };
    let pixels = image.pixels.clone();
    let task =
        std::thread::spawn(move || load_input(Input::Image(image), true, &AtomicBool::new(false)));
    let prepared = task.join().unwrap().unwrap().unwrap();
    assert!(prepared.image.pixels.same_storage(&pixels));
    assert_eq!((prepared.image.width, prepared.image.height), (2, 2));
    drop(pixels);
    drop(prepared.region);
    let weak = prepared.image.pixels.downgrade();
    assert!(
        load_input(Input::Image(prepared.image), true, &AtomicBool::new(true))
            .unwrap()
            .is_none()
    );
    assert!(weak.upgrade().is_none());

    let bytes: crate::pixels::Pixels = vec![0; 4].into();
    let weak = bytes.downgrade();
    let result = start_worker(
        || false,
        || panic!("no timer to roll back"),
        move |_| {
            drop(bytes);
            panic!("decoder must not start");
        },
    );
    assert_eq!(result.err().unwrap().code(), E_FAIL);
    assert!(weak.upgrade().is_none());

    let steps = std::cell::Cell::new(0);
    let advance = |expected| assert_eq!(steps.replace(expected + 1), expected);
    let spawn_err = start_worker(
        || {
            advance(0);
            true
        },
        || advance(2),
        |_| {
            advance(1);
            Err(std::io::Error::other("fixture spawn failure"))
        },
    );
    assert_eq!(spawn_err.err().unwrap().message(), "fixture spawn failure");
    assert_eq!(steps.get(), 3);

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("native/assets/branding/32x32.png");
    let loaded = std::thread::spawn(move || load(path, true, &AtomicBool::new(false)))
        .join()
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!((loaded.image.width, loaded.image.height), (32, 32));
    assert_eq!(loaded.image.pixels.len(), 4096);

    assert!(load(
        PathBuf::from("nonexistent-native-test-image"),
        true,
        &AtomicBool::new(true)
    )
    .unwrap()
    .is_none());
}

#[test]
fn encoded_and_dibv5_decoders_honor_stop_and_release_inputs() {
    use super::super::image::Image;
    let _apartment = Apartment::new().unwrap();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/branding/32x32.png");
    let png = std::fs::read(&path).unwrap();
    for stop_on in [1, 2] {
        for encoded in [false, true] {
            let checks = std::cell::Cell::new(0);
            let stopped = || {
                checks.set(checks.get() + 1);
                checks.get() >= stop_on
            };
            let result = if encoded {
                Image::from_encoded_with_cancel(&png, &stopped)
            } else {
                Image::open_with_cancel(&path, &stopped)
            };
            assert_eq!(result.err().unwrap().message(), "Image decode cancelled");
            assert_eq!(checks.get(), stop_on);
        }
    }
    assert!(Image::from_encoded(&[]).is_err());

    let clip_img = Image {
        width: 4,
        height: 4,
        pixels: [16, 32, 64, 128].repeat(16).into(),
    };
    let mut editor = crate::editor::Editor::with_layers(crate::erase_layers::Layers {
        size: (4, 4),
        base: clip_img.pixels.clone(),
        annotations: None,
        annotation_size: None,
    })
    .unwrap();
    editor
        .crop_to(crate::crop_geometry::Rect {
            x: 1.0,
            y: 1.0,
            width: 2.0,
            height: 2.0,
        })
        .unwrap();
    let payload = super::super::export::clipboard_payload(&clip_img, &editor).unwrap();
    let weak = payload.png.downgrade();
    let result = std::thread::spawn(move || {
        load_input(Input::Encoded(payload.png), true, &AtomicBool::new(false))
    })
    .join()
    .unwrap()
    .unwrap()
    .unwrap();
    assert_eq!((result.image.width, result.image.height), (2, 2));
    assert_eq!(result.image.pixels.len(), 16);
    for pixel in result.image.pixels.chunks_exact(4) {
        for (actual, expected) in pixel.iter().zip([16i32, 32, 64, 128]) {
            assert!((*actual as i32 - expected).abs() <= 1);
        }
    }
    assert!(weak.upgrade().is_none());

    assert!(load_input(
        Input::Encoded(vec![0; 32].into()),
        false,
        &AtomicBool::new(false)
    )
    .is_err());
    assert!(load_input(
        Input::Encoded(vec![0; 32].into()),
        false,
        &AtomicBool::new(true)
    )
    .unwrap()
    .is_none());

    let dib_img = Image {
        width: 2,
        height: 1,
        pixels: vec![10, 20, 30, 128, 0, 0, 0, 0].into(),
    };
    let dib_ed = crate::editor::Editor::with_layers(crate::erase_layers::Layers {
        size: (2, 1),
        base: dib_img.pixels.clone(),
        annotations: None,
        annotation_size: None,
    })
    .unwrap();
    let dib_payload = super::super::export::clipboard_payload(&dib_img, &dib_ed).unwrap();
    let dib_weak = dib_payload.dibv5.downgrade();
    let dib_res = std::thread::spawn(move || {
        load_input(Input::Dib(dib_payload.dibv5), true, &AtomicBool::new(false))
    })
    .join()
    .unwrap()
    .unwrap()
    .unwrap();
    assert_eq!((dib_res.image.width, dib_res.image.height), (2, 1));
    for (actual, expected) in dib_res.image.pixels.iter().zip(dib_img.pixels.iter()) {
        assert!((*actual as i32 - *expected as i32).abs() <= 1);
    }
    assert!(dib_weak.upgrade().is_none());
    assert!(load_input(
        Input::Dib(vec![0; 32].into()),
        false,
        &AtomicBool::new(false)
    )
    .is_err());
    assert!(load_input(
        Input::Dib(vec![0; 32].into()),
        false,
        &AtomicBool::new(true)
    )
    .unwrap()
    .is_none());
}

#[test]
fn document_token_invalidates_on_gesture_revision_or_source_replacement() {
    let mut canvas = Canvas::new(None).unwrap();
    let token = DocumentToken::capture(&canvas);
    assert!(token.matches(&canvas));
    canvas
        .editor
        .begin(Tool::Brush, Point { x: 1.0, y: 1.0 })
        .unwrap();
    assert!(!token.matches(&canvas));
    canvas.editor.cancel();
    assert!(token.matches(&canvas));
    canvas.selection_drag = Some((Point::default(), Point::default()));
    assert!(!token.matches(&canvas));
    canvas.selection_drag = None;
    canvas
        .editor
        .begin(Tool::Brush, Point { x: 1.0, y: 1.0 })
        .unwrap();
    canvas.editor.commit();
    canvas.editor.undo();
    assert!(
        !token.matches(&canvas),
        "undo to visually empty is still a different revision"
    );

    let image = super::super::image::Image {
        width: 1,
        height: 1,
        pixels: vec![0; 4].into(),
    };
    let mut canvas = Canvas::new(Some(image.clone())).unwrap();
    let token = DocumentToken::capture(&canvas);
    canvas
        .replace_image(super::super::image::Image {
            width: 1,
            height: 1,
            pixels: vec![0; 4].into(),
        })
        .unwrap();
    assert!(!token.matches(&canvas));
    assert_eq!(canvas.editor.revision(), 0);

    let mut shared = Canvas::new(Some(image.clone())).unwrap();
    let token = DocumentToken::capture(&shared);
    shared.replace_image(image).unwrap();
    assert_eq!(shared.editor.revision(), 0);
    assert!(!token.matches(&shared));

    let mut empty = Canvas::new(None).unwrap();
    let token = DocumentToken::capture(&empty);
    empty.editor = crate::editor::Editor::default();
    assert!(!token.matches(&empty));
    let token = DocumentToken::capture(&empty);
    empty.editor = empty.editor.export_snapshot();
    assert!(!token.matches(&empty));
}
